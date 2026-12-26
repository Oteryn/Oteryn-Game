//! COIN-EXCHANGE-1 through real NPC_TALK dispatch and runtime-role PostgreSQL.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::foundation::{
    ChannelContentPin, MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements,
};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::sync::Arc;

#[test]
fn coin_exchange_postgres_dispatch_rates_refusals_replay_and_custody() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario(false).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "coin exchange PostgreSQL thread panicked")??;
    Ok(())
}

#[test]
fn coin_exchange_postgres_runtime_available_while_database_waits() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(
        "coin-exchange-runtime",
        || scenario(true),
    )
}

fn scenario(probe_runtime: bool) -> TestResult {
    run(async move |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "coin_exchange", true, false).await?;
        eprintln!("POSTGRES_STARTED COIN-EXCHANGE-1");
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active content")?;
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            (2, 0, 7),
        );
        let dependencies = Dependencies::with_content(
            channel_pin,
            crate::content::qualify_native_entry_room(world).map_err(debug)?,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let (consumer, clock, _activation, _proof) = purchase_fixture::current(id(40));
        let coordinator =
            SpellPremiumCoordinator::new(consumer.clone(), Some(clock), None, Some(h.root.clone()));
        let mut owner = dependencies.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.premium_coordinator = Some(&coordinator);
        owner.admit_premium(id(40), dependencies.admitted.game_session_id);
        let catalogue = NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(debug)?;
        let model = catalogue.service_model_for_project().map_err(debug)?;
        owner
            .states
            .chat
            .install_npc_talk(Arc::new(NpcTalkBook::from_model(&model)));
        let session = dependencies.admitted.game_session_id;
        owner
            .states
            .chat
            .admit(session, "Fixture Hero", owner.owner_now());
        owner.states.chat.set_npc_service(session);
        let npc = {
            let mut runtime = dependencies.runtime.lock().await;
            runtime
                .initialize_first_entry_position(dependencies.actor)
                .map_err(debug)?;
            let spot = runtime
                .read_actor_position(dependencies.actor)
                .map_err(debug)?
                .position();
            runtime
                .place_npcs(
                    &NpcPlacementTable {
                        npcs: vec![NpcPlacements {
                            key: "oteryn:npc.paulie".into(),
                            placements: vec![NpcPlacement {
                                floor: -i8::try_from(spot.floor)?,
                                x: u16::try_from(spot.x + 1)?,
                                y: u16::try_from(spot.y)?,
                                direction: MovementFacing::South,
                            }],
                        }],
                    },
                    |_| true,
                    true,
                )
                .map_err(debug)?;
            let placed = runtime.visible_entities().npcs[0];
            EntityRef {
                identity: placed.actor.placement_identity(),
                generation: placed.generation,
            }
        };

        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|_| "fence")?
            .ok_or("fence")?
            .item_fence();
        let command = |command_id| UseCommand {
            game_session_id: session,
            command_id,
            item_fence: Some(fence),
        };
        // Bank and depot contain funds independently of the carried purse.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        // Seed the same relationally complete balance/ledger shape as the bank fixtures.
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            crate::durability::item_fee_burn::test_support::item(
                238,
                "oteryn:item.tibia.i2854",
                "definition-r1",
                1,
            ),
        ))
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO game_account_bank_operations(operation_occurrence_id,transaction_id,event_id,kind,request_binding,acting_character_id,account_id,world_id,channel_id,runtime_scope_ownership_generation,amount,outcome,occurred_at,envelope_sha256,committed_at,planned_platinum_item_instance_id,planned_gold_item_instance_id,backpack_item_instance_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,sha256('seed'),encode($4,'hex')::uuid,encode($5,'hex')::uuid,encode($6,'hex')::uuid,encode($7,'hex')::uuid,1,100000,0,1,sha256('seed'),0,encode($8,'hex')::uuid,encode($9,'hex')::uuid,encode($10,'hex')::uuid)").bind(id(235).as_slice()).bind(id(232).as_slice()).bind(id(234).as_slice()).bind(id(41).as_slice()).bind(id(40).as_slice()).bind(id(42).as_slice()).bind(id(43).as_slice()).bind(id(236).as_slice()).bind(id(237).as_slice()).bind(id(238).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_account_bank_entries(entry_id,transaction_id,account_id,world_id,kind,amount,balance_before,balance_after,acting_character_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,100000,0,100000,encode($5,'hex')::uuid)").bind(id(233).as_slice()).bind(id(232).as_slice()).bind(id(40).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_account_bank_balances(account_id,world_id,balance,last_entry_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,100000,encode($3,'hex')::uuid)").bind(id(40).as_slice()).bind(id(42).as_slice()).bind(id(233).as_slice()).execute(&mut *tx).await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            crate::durability::item_fee_burn::test_support::item(
                240,
                "oteryn:item.tibia.i3031",
                "definition-r1",
                100,
            ),
        ))
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO game_item_character_depot_locations(item_instance_id,world_id,character_id,town_id,box_number,ordinal) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,1,1)").bind(id(240).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        let untouched = outside(&h).await?;
        let mut next = 1;
        let greeted = owner
            .npc_talk(
                dependencies.actor,
                command(next),
                NpcTalkIntent {
                    npc_actor: npc,
                    text: "hi".into(),
                },
            )
            .await;
        assert_eq!(greeted.disposition, NpcIntentDisposition::Ok);
        next += 1;
        // Crystal checks bank-account commands before exchange topics. A balance request made
        // while an exchange is waiting for its amount must therefore cancel that exchange and
        // reach the existing durable Bank owner, rather than produce an insufficient-coin line.
        for (text, expected) in [
            ("change gold", "How many platinum coins would you like to get?"),
            (
                "balance",
                "That is a tidy sum. Your account balance is 100000 gold.",
            ),
            ("change gold", "How many platinum coins would you like to get?"),
            ("deposit 0", "You do not have enough gold."),
        ] {
            tokio::time::sleep(std::time::Duration::from_millis(260)).await;
            let outcome = owner
                .npc_talk(
                    dependencies.actor,
                    command(next),
                    NpcTalkIntent {
                        npc_actor: npc,
                        text: text.into(),
                    },
                )
                .await;
            assert_eq!(outcome.disposition, NpcIntentDisposition::Ok, "{text}");
            assert_eq!(outcome.conversation.ok_or("reply")?.lines, [expected]);
            next += 1;
        }
        // Four real dialogues, whole-stack room, merge, insufficient funds, full bag, zero amount.
        for (round, input, count, receiver, fill, words, expected, input_after, output_after) in [
            (
                0,
                "3031",
                100,
                None,
                19,
                vec!["change gold", "1", "yes"],
                "Here you are.",
                0,
                1,
            ),
            (
                1,
                "3035",
                1,
                None,
                0,
                vec!["change platinum", "gold", "1", "yes"],
                "Here you are.",
                0,
                100,
            ),
            (
                2,
                "3035",
                100,
                None,
                0,
                vec!["change platinum", "crystal", "1 crystal", "yes"],
                "Here you are.",
                0,
                1,
            ),
            (
                3,
                "3043",
                1,
                None,
                0,
                vec!["change crystal", "1", "yes"],
                "Here you are.",
                0,
                100,
            ),
            (
                4,
                "3031",
                100,
                Some(("3035", 99)),
                18,
                vec!["change gold", "1", "yes please"],
                "Here you are.",
                0,
                100,
            ),
            (
                5,
                "3031",
                99,
                None,
                0,
                vec!["change gold", "1", "yes"],
                "Sorry, you do not have enough gold coins.",
                99,
                0,
            ),
            (
                6,
                "3035",
                2,
                None,
                19,
                vec!["change platinum", "gold", "1", "yes"],
                "There is not enough room in your backpack.",
                2,
                0,
            ),
            (
                7,
                "3031",
                100,
                None,
                0,
                vec!["change gold", "0"],
                "Sorry, you do not have enough gold coins.",
                100,
                0,
            ),
        ] {
            seed(&h, round, input, count, receiver, fill).await?;
            if round == 7 {
                nest_last_purse(&h).await?;
            }
            let before = inventory(&h).await?;
            let output = match (input, words.get(1).copied()) {
                ("3031", _) | ("3043", _) => "3035",
                ("3035", Some("gold")) => "3031",
                _ => "3043",
            };
            let mut last = 0;
            for text in words {
                // The real owner rate window uses wall time. Keep this test under its limit.
                tokio::time::sleep(std::time::Duration::from_millis(260)).await;
                last = next;
                let exchange = owner.npc_talk(
                    dependencies.actor,
                    command(next),
                    NpcTalkIntent {
                        npc_actor: npc,
                        text: text.into(),
                    },
                );
                let outcome = if probe_runtime && round == 0 && text == "yes" {
                    let mut blocker = h.pool.begin().await?;
                    let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                        .fetch_one(&mut *blocker).await?;
                    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:coin-exchange:'||encode($1,'hex')||':'||$2,0))")
                        .bind(session.as_bytes().as_slice()).bind(next.to_string())
                        .execute(&mut *blocker).await?;
                    let probe = async {
                        tokio::time::timeout(std::time::Duration::from_secs(5), async {
                            loop {
                                let blocked: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid)))")
                                    .bind(blocker_pid).fetch_one(&h.pool).await?;
                                if blocked {
                                    break Ok::<_, sqlx::Error>(());
                                }
                                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                            }
                        }).await??;
                        let available = dependencies.runtime.try_lock().is_ok();
                        blocker.rollback().await?;
                        Ok::<_, Box<dyn std::error::Error>>(available)
                    };
                    let (outcome, available) = tokio::join!(exchange, probe);
                    assert!(available?, "Channel runtime is available while coin exchange is blocked in PostgreSQL");
                    outcome
                } else {
                    exchange.await
                };
                assert!(!outcome.unknown, "round {round} {text}: storage unknown");
                assert_eq!(
                    outcome.disposition,
                    NpcIntentDisposition::Ok,
                    "round {round} {text}"
                );
                let line = outcome.conversation.ok_or("reply")?.lines;
                if text == "1" || text == "1 crystal" {
                    let quote = match (input, output) {
                        ("3031", "3035") => "So you would like me to change 100 of your gold coins into 1 platinum coins?",
                        ("3035", "3031") => "So you would like me to change 1 of your platinum coins into 100 gold coins for you?",
                        ("3035", "3043") => "So you would like me to change 100 of your platinum coins into 1 crystal coins for you?",
                        ("3043", "3035") => "So you would like me to change 1 of your crystal coins into 100 platinum coins for you?",
                        _ => return Err("unexpected coin direction".into()),
                    };
                    assert_eq!(line, [quote], "round {round} quote");
                    assert_eq!(inventory(&h).await?, before, "the quote does not exchange");
                }
                if text == "yes" || text == "yes please" || text == "0" {
                    assert_eq!(line, [expected], "round {round}");
                }
                next += 1;
            }
            assert_eq!(
                quantity(&h, input).await?,
                input_after,
                "round {round} input"
            );
            assert_eq!(
                quantity(&h, output).await?,
                output_after,
                "round {round} output"
            );
            assert_eq!(outside(&h).await?, untouched, "bank/depot round {round}");
            if round >= 5 {
                assert_eq!(inventory(&h).await?, before, "refusal is atomic");
            }
            if round < 7 {
                let after = inventory(&h).await?;
                let replay = owner
                    .resume_npc_bank(dependencies.actor, command(last))
                    .await
                    .ok_or("retained exchange")?;
                assert!(!replay.unknown);
                assert_eq!(replay.conversation.ok_or("replay reply")?.lines, [expected]);
                assert_eq!(
                    inventory(&h).await?,
                    after,
                    "replay must not exchange twice"
                );
            }
            if probe_runtime {
                break;
            }
        }

        if probe_runtime {
            // Another Character has enough gold to exchange. The actor's empty
            // purse still cannot use those coins or the independent bank/depot funds.
            let foreign = sqlx::query("INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,name) SELECT encode($1,'hex')::uuid,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,'Foreign Coin Owner' FROM game_character_roots WHERE character_id=encode($2,'hex')::uuid")
                .bind(id(90).as_slice()).bind(id(41).as_slice()).execute(&h.pool).await?;
            assert_eq!(foreign.rows_affected(), 1);
            super::item_look_fixtures::seed_character_backpack(
                &h, 90, 98, &[("oteryn:item.tibia.i3031", 100)],
            ).await?;
            assert_eq!(quantity(&h, "3031").await?, 0);
            let before = inventory(&h).await?;
            let mut last = None;
            for text in ["change gold", "1", "yes"] {
                tokio::time::sleep(std::time::Duration::from_millis(260)).await;
                let reply = owner
                    .npc_talk(
                        dependencies.actor,
                        command(next),
                        NpcTalkIntent { npc_actor: npc, text: text.into() },
                    )
                    .await;
                assert_eq!(reply.disposition, NpcIntentDisposition::Ok);
                assert!(!reply.inventory_changed);
                assert!(!reply.unknown);
                last = reply.conversation;
                next += 1;
            }
            assert_eq!(
                last.ok_or("empty purse refusal line")?.lines,
                ["Sorry, you do not have enough gold coins."]
            );
            assert_eq!(inventory(&h).await?, before);
            assert_eq!(outside(&h).await?, untouched);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }

        // A storage failure after acceptance leaves a recoverable original command. Use nested
        // input stacks in this final purse and recover through the connection adapter.
        sqlx::raw_sql("CREATE FUNCTION coinx_test_failure() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'injected coinx finalization failure'; END $$; CREATE TRIGGER coinx_test_failure BEFORE UPDATE ON game_coin_exchange_receipts FOR EACH ROW EXECUTE FUNCTION coinx_test_failure();").execute(&h.pool).await?;
        let before = inventory(&h).await?;
        for text in ["change gold", "1", "yes"] {
            tokio::time::sleep(std::time::Duration::from_millis(260)).await;
            let outcome = owner
                .npc_talk(
                    dependencies.actor,
                    command(next),
                    NpcTalkIntent {
                        npc_actor: npc,
                        text: text.into(),
                    },
                )
                .await;
            assert_eq!(outcome.unknown, text == "yes");
            next += 1;
        }
        assert_eq!(inventory(&h).await?, before);
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM game_coin_exchange_receipts WHERE result=0"
            )
            .fetch_one(&h.pool)
            .await?,
            1
        );
        sqlx::raw_sql("DROP TRIGGER coinx_test_failure ON game_coin_exchange_receipts; DROP FUNCTION coinx_test_failure();").execute(&h.pool).await?;
        let mut stale = fence;
        stale.connection_generation =
            crate::foundation::ConnectionGeneration::new(fence.connection_generation.get() + 1)
                .map_err(debug)?;
        let held = owner
            .resume_npc_bank(
                dependencies.actor,
                UseCommand {
                    game_session_id: session,
                    command_id: next - 1,
                    item_fence: Some(stale),
                },
            )
            .await
            .ok_or("held stale exchange")?;
        assert!(held.unknown);
        assert_eq!(inventory(&h).await?, before);
        let recovered = owner
            .resume_npc_bank(dependencies.actor, command(next - 1))
            .await
            .ok_or("pending original exchange")?;
        assert!(!recovered.unknown);
        assert_eq!(
            recovered.conversation.ok_or("recovered reply")?.lines,
            ["Here you are."]
        );
        assert_eq!(quantity(&h, "3031").await?, 0);
        assert_eq!(quantity(&h, "3035").await?, 1);
        assert_eq!(outside(&h).await?, untouched);
        // Retirement cannot lose the receipt, nor may a replay reopen a retired conversation.
        owner.states.npc_conversations.forget(session);
        owner.states.chat.forget(session);
        let after = inventory(&h).await?;
        let replay = owner
            .resume_npc_bank(dependencies.actor, command(next - 1))
            .await
            .ok_or("historical exchange")?;
        assert!(!replay.unknown);
        assert_eq!(replay.conversation.ok_or("historical reply")?.open, None);
        assert_eq!(inventory(&h).await?, after);
        assert!(sqlx::query("UPDATE game_coin_exchange_receipts SET amount=amount+1 WHERE command_id=$1::text::numeric").bind((next-1).to_string()).execute(&h.pool).await.is_err());
        assert_eq!(inventory(&h).await?, after);
        // Reapplying the migration must retain all receipts and proof arms.
        sqlx::raw_sql(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../apps/game-server/migrations/0317_coin_exchange_receipts.sql"
        )))
        .execute(&h.pool)
        .await?;
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_coin_exchange_receipts")
                .fetch_one(&h.pool)
                .await?,
            8
        );
        eprintln!("POSTGRES_COMPLETED COIN-EXCHANGE-1 all rates, refusals, replay, bank/depot");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
async fn quantity(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("WITH RECURSIVE t AS (SELECT item_instance_id FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid UNION ALL SELECT e.item_instance_id FROM t JOIN (SELECT item_instance_id,parent_item_instance_id FROM game_item_container_entries UNION ALL SELECT item_instance_id,parent_item_instance_id FROM game_item_nested_entries)e ON e.parent_item_instance_id=t.item_instance_id) SELECT coalesce(sum(i.quantity),0)::bigint FROM t JOIN game_item_instances i USING(item_instance_id) WHERE i.lifecycle=1 AND i.definition_production_key=$2").bind(id(41).as_slice()).bind(format!("oteryn:item.tibia.i{key}")).fetch_one(&h.pool).await?)
}
async fn inventory(h: &Harness) -> TestResult<serde_json::Value> {
    Ok(sqlx::query_scalar("SELECT coalesce(jsonb_agg(to_jsonb(i) ORDER BY i.item_instance_id),'[]') FROM game_item_instances i WHERE i.world_id=encode($1,'hex')::uuid").bind(id(42).as_slice()).fetch_one(&h.pool).await?)
}
async fn outside(h: &Harness) -> TestResult<serde_json::Value> {
    Ok(sqlx::query_scalar("SELECT jsonb_build_array((SELECT jsonb_agg(to_jsonb(b)) FROM game_account_bank_balances b),(SELECT jsonb_agg(to_jsonb(e)) FROM game_account_bank_entries e),(SELECT jsonb_agg(to_jsonb(d)) FROM game_item_character_depot_locations d),(SELECT to_jsonb(i) FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid))").bind(id(240).as_slice()).fetch_one(&h.pool).await?)
}
async fn seed(
    h: &Harness,
    round: u8,
    input: &str,
    count: u32,
    receiver: Option<(&str, u32)>,
    fill: u8,
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM game_item_container_entries WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice())
        .execute(&mut *tx)
        .await?;
    let base = 60 + round * 23;
    let item = |offset, key: &str, count| {
        crate::durability::item_fee_burn::test_support::item(
            base + offset,
            key,
            "definition-r1",
            count,
        )
    };
    sqlx::raw_sql(sqlx::AssertSqlSafe(item(0, "oteryn:item.tibia.i2854", 1)))
        .execute(&mut *tx)
        .await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(item(
        1,
        &format!("oteryn:item.tibia.i{input}"),
        count,
    )))
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)").bind(id(41).as_slice()).bind(id(base).as_slice()).bind(id(42).as_slice()).bind(id(245).as_slice()).execute(&mut *tx).await?;
    let mut entries = vec![base + 1];
    if let Some((key, quantity)) = receiver {
        sqlx::raw_sql(sqlx::AssertSqlSafe(item(
            2,
            &format!("oteryn:item.tibia.i{key}"),
            quantity,
        )))
        .execute(&mut *tx)
        .await?;
        entries.push(base + 2);
        if key == input {
            // Domain 9 displays newest ordinals first. The wire helper selects the first
            // matching definition, so keep the intended source ahead of a same-coin sibling.
            entries.swap(0, 1);
        }
    }
    for n in 0..fill {
        let offset = 3 + n;
        sqlx::raw_sql(sqlx::AssertSqlSafe(item(
            offset,
            "oteryn:item.tibia.i3577",
            1,
        )))
        .execute(&mut *tx)
        .await?;
        entries.push(base + offset);
    }
    for (ordinal, entry) in entries.into_iter().enumerate() {
        sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5::bigint,encode($6,'hex')::uuid)").bind(id(41).as_slice()).bind(id(base).as_slice()).bind(id(entry).as_slice()).bind(id(42).as_slice()).bind(i64::try_from(ordinal+1)?).bind(id(246).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn nest_last_purse(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        crate::durability::item_fee_burn::test_support::item(
            224,
            "oteryn:item.tibia.i2854",
            "definition-r1",
            1,
        ),
    ))
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(222).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,2,encode($5,'hex')::uuid)").bind(id(41).as_slice()).bind(id(221).as_slice()).bind(id(224).as_slice()).bind(id(42).as_slice()).bind(id(246).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,encode($4,'hex')::uuid)").bind(id(222).as_slice()).bind(id(42).as_slice()).bind(id(224).as_slice()).bind(id(246).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

#[test]
fn coin_use_postgres_wire_atomic_replay_and_refusals() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| coin_use_scenario(false).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "coin use PostgreSQL thread panicked")??;
    Ok(())
}

#[test]
fn coin_use_lost_acceptance_ack_finalizes_on_recovery() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("coin-acceptance", || {
        coin_use_scenario(true)
    })
}

fn coin_use_scenario(lose_acceptance_ack: bool) -> TestResult {
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::FirstEntryOutcome;
    use crate::gameplay_transport::item_view::ItemKey;
    use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget, encode_item_use_intent};
    run(async move |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "coin_use", true, false).await?;
        eprintln!("POSTGRES_STARTED goldconvr");
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("index")?;
        let channel_pin = ChannelContentPin::from_activation(world, pin.activation_sequence(), pin.identity().server_artifact_digest(), pin.identity().client_artifact_digest(), pin.frame_binding().digest(), pin.qualified_room().map_revision_digest(), (2, 0, 7));
        let deps = Dependencies::with_content(channel_pin, crate::content::qualify_native_entry_room(world).map_err(debug)?, crate::spell::cast::v1_spell_book().map_err(debug)?)?;
        // Item USE and its NotPossible result require the bundle-world capability offer.
        // Supply the real map snapshot required by that offer, rather than a room-only owner.
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let bag = "oteryn:item.tibia.i2854";
        let gold = "oteryn:item.tibia.i3031";
        let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
            (bag, reference(bag).ok_or("bag definition")?.get() - 1),
            (gold, reference(gold).ok_or("gold definition")?.get() - 1),
        );
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let map = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: crate::map::overlay::TilePos { x: 2, y: 0, floor: -7 },
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| {
                let policy = native.item_policy(key, "definition-r1")?.record();
                let crate::content::ReferenceItemField::Known(physical) = &policy.semantics.physical else { return None; };
                Some(crate::map::facts::ItemDefinition {
                    reference: reference(key)?,
                    solid: policy.attributes.blocks_movement,
                    blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                    pickupable: physical.pickupable == crate::content::ReferenceItemField::Known(true),
                    door: false,
                })
            },
        ).map_err(debug)?;
        let cells = map.movement_cells(deps.room.movement_cells()).map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        super::initialize_positioned_actor_with_lease(&owner, &deps).await?;
        let fence = owner.current_quest_fence(deps.admitted.game_session_id).await.map_err(|_| "fence")?.ok_or("fence")?.item_fence();
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING").bind(id(41).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(owner.offered_capabilities(), &[4,6,11,15,18,171]).ok_or("capabilities")?;
        assert!(admitted.continuity.selected_capabilities.contains(
            oteryn_protocol_oteryn::coin_conversion::CAPABILITY_COIN_CONVERSION_V1,
        ));
        assert!(admitted.continuity.selected_capabilities.contains(
            oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
        ));
        assert!(admitted.continuity.selected_capabilities.contains(
            oteryn_protocol_oteryn::world_object::CAPABILITY_WORLD_INTERACTION_V1,
        ));
        let intent = UseIntent { target: UseTarget::Item(std::num::NonZeroU64::new(1).ok_or("handle")?), use_with: None, use_with_map_item: None, use_with_position: None };
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        if lose_acceptance_ack {
            let result = lost_coin_acceptance(&h, &owner, admitted, &payload).await;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            return result;
        }
        for (command_index, (round, input, count, receiver, fill, expected, remaining, output, output_count)) in [
            (0, "3031", 100, None, 19, UseDisposition::Committed, 0, "3035", 1),
            (1, "3035", 100, None, 0, UseDisposition::Committed, 0, "3043", 1),
            (2, "3035", 2, None, 0, UseDisposition::Committed, 1, "3031", 100),
            (3, "3043", 2, None, 0, UseDisposition::Committed, 1, "3035", 100),
            (4, "3035", 2, None, 19, UseDisposition::NotPossible, 2, "3031", 0),
            (5, "3031", 99, Some(("3031",1)), 0, UseDisposition::NotPossible, 99, "3035", 0),
            (6, "3031", 100, Some(("3035",99)), 18, UseDisposition::Committed, 0, "3035", 100),
            (8, "3035", 2, None, 7, UseDisposition::NotPossible, 2, "3031", 0),
        ].into_iter().enumerate() {
            seed(&h, round, input, count, receiver, fill).await?;
            // A level-one character has free slots but cannot carry the heavy inventory.
            let previous_level: i64 = sqlx::query_scalar("SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
            if round == 8 {
                let mut tx = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
                sqlx::query("UPDATE game_character_progression_state SET level=1 WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).execute(&mut *tx).await?;
                sqlx::query("UPDATE game_item_instances SET definition_production_key='oteryn:item.tibia.i43872' WHERE item_instance_id IN (SELECT item_instance_id FROM game_item_container_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid) AND definition_production_key='oteryn:item.tibia.i3577'").bind(id(244).as_slice()).execute(&mut *tx).await?;
                tx.commit().await?;
            }
            let source = id(61 + round*23);
            let before = h.root.read_character_backpack(&authority, fence.character_id).await?.ok_or("before")?;
            let key = format!("oteryn:item.tibia.i{input}");
            let definition = index.definition_ref("Item", &key, "definition-r1").ok_or("coin definition")?;
            let command_id = u64::try_from(command_index)? + 1;
            let diagnostic_command = crate::foundation::CommandRef::new(
                fence.game_session_id,
                crate::foundation::CommandId::new(command_id).map_err(debug)?,
            );
            let (exchange_result, commits) = crate::durability::coin_exchange::audit_commit_probe::capture(
                &h.root,
                diagnostic_command,
                super::item_craft_fixtures::exchange(&owner, admitted, command_id, &payload, Some(definition)),
            ).await;
            let (end, result, _) = match exchange_result {
                Ok(result) => result,
                Err(error) => {
                    report_coin_use_failure(&h, diagnostic_command, source, &commits, error.as_ref()).await;
                    return Err(error);
                }
            };
            assert_eq!(commits.overflow, 0, "round {round} commit audit overflow");
            assert!(
                commits
                    .commits
                    .iter()
                    .any(|commit| commit.phase == "acceptance" && commit.outcome == "Committed"),
                "round {round} did not commit acceptance: {commits:?}"
            );
            assert!(
                commits
                    .commits
                    .iter()
                    .any(|commit| commit.phase == "finalization" && commit.outcome == "Committed"),
                "round {round} did not reach execution finalization: {commits:?}"
            );
            assert_eq!(result, expected, "round {round}");
            let retained_source: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(item_source) FROM game_coin_exchange_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric")
                .bind(fence.game_session_id.as_bytes().as_slice()).bind(command_id.to_string()).fetch_one(&h.pool).await?;
            assert_eq!(retained_source, source, "round {round} exact source");
            let after = h.root.read_character_backpack(&authority, fence.character_id).await?.ok_or("after")?;
            let source_quantity: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(source.as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(source_quantity, remaining);
            let output_key = format!("oteryn:item.tibia.i{output}");
            assert_eq!(after.entries.iter().filter(|e| e.item.definition.production_key==output_key).map(|e| e.item.quantity).sum::<u32>(), output_count);
            if expected == UseDisposition::NotPossible { assert_eq!(before, after); }
            // A new composition has no runtime result cache. Its receipt must converge even for
            // retired inputs, and cannot borrow another stack or replay a bank command.
            let mut restarted = deps.owner(&h, &authority);
            restarted.active_generation = Some(active);
            restarted.movement_cells = (&cells).into();
            let replay = restarted.use_item_completion(deps.actor, UseCommand { game_session_id: fence.game_session_id, command_id, item_fence: Some(fence) }, ItemKey::Instance(source)).await.ok_or_else(|| format!("round {round} replay"))?;
            assert_eq!(replay.disposition, expected);
            assert_eq!(h.root.read_character_backpack(&authority, fence.character_id).await?.ok_or("replayed")?, after);
            if round == 8 {
                let mut tx = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
                sqlx::query("UPDATE game_character_progression_state SET level=$2 WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).bind(previous_level).execute(&mut *tx).await?;
                tx.commit().await?;
            }
            admitted = end;
        }
        // An accepted command survives a finalization failure. No partial coin mutation is visible;
        // the replacement owner resumes that exact source without relying on the retired view.
        seed(&h, 7, "3031", 100, None, 0).await?;
        let before = h.root.read_character_backpack(&authority, fence.character_id).await?.ok_or("failure before")?;
        let command = UseCommand { game_session_id: fence.game_session_id, command_id: 9, item_fence: Some(fence) };
        let mut stale = fence;
        stale.character_lease_generation += 1;
        assert!(owner.use_item_completion(deps.actor, UseCommand { item_fence: Some(stale), ..command }, ItemKey::Instance(id(222))).await.is_none());
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_coin_exchange_receipts WHERE command_id=9").fetch_one(&h.pool).await?, 0);
        assert_eq!(h.root.read_character_backpack(&authority, fence.character_id).await?.ok_or("stale unchanged")?, before);
        let diagnostic_command = crate::foundation::CommandRef::new(
            fence.game_session_id,
            crate::foundation::CommandId::new(9).map_err(debug)?,
        );
        let (failed, commits) = crate::durability::coin_exchange::audit_commit_probe::capture(
            &h.root,
            diagnostic_command,
            crate::durability::coin_exchange::with_interrupted_coin_finalization(
                owner.use_item_completion(deps.actor, command, ItemKey::Instance(id(222))),
            ),
        )
        .await;
        assert!(failed.is_none());
        h.root.await_ready().await?;
        assert!(
            commits
                .commits
                .iter()
                .any(|commit| commit.phase == "acceptance" && commit.outcome == "Committed"),
            "fault must leave acceptance committed: {commits:?}"
        );
        assert!(
            commits.commits.iter().any(|commit| {
                commit.phase == "finalization" && commit.outcome == "CommitOutcomeUnknown"
            }),
            "fault must occur at execution finalization: {commits:?}"
        );
        assert_eq!(h.root.read_character_backpack(&authority, fence.character_id).await?.ok_or("failure after")?, before);
        let pending: i64 = sqlx::query_scalar("SELECT count(*) FROM game_coin_exchange_receipts WHERE result=0 AND command_id=9").fetch_one(&h.pool).await?;
        assert_eq!(pending, 1);
        let mut restarted = deps.owner(&h, &authority);
        restarted.active_generation = Some(active);
        restarted.movement_cells = (&cells).into();
        assert!(restarted.resume_npc_bank(deps.actor, command).await.is_none());
        assert_eq!(h.root.read_character_backpack(&authority, fence.character_id).await?.ok_or("bank cannot resume use")?, before);
        // A different source under the same command is rejected before executing the pending use.
        let mismatch = restarted
            .use_item_completion(deps.actor, command, ItemKey::Instance(id(221)))
            .await
            .ok_or("mismatched source must receive a refusal")?;
        assert_eq!(mismatch.disposition, UseDisposition::Rejected);
        assert_eq!(h.root.read_character_backpack(&authority, fence.character_id).await?.ok_or("mismatch")?, before);
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_coin_exchange_receipts WHERE result=0 AND command_id=9").fetch_one(&h.pool).await?, 1);
        let recovered = restarted.use_item_completion(deps.actor, command, ItemKey::Instance(id(222))).await.ok_or("pending recovery")?;
        assert_eq!(recovered.disposition, UseDisposition::Committed);
        let after = h.root.read_character_backpack(&authority, fence.character_id).await?.ok_or("recovered")?;
        assert_eq!(after.entries.len(), 1);
        assert_eq!(after.entries[0].item.definition.production_key, "oteryn:item.tibia.i3035");
        assert_eq!(after.entries[0].item.quantity, 1);
        assert_eq!(restarted.use_item_completion(deps.actor, command, ItemKey::Instance(id(222))).await.ok_or("recovered replay")?.disposition, UseDisposition::Committed);
        assert_eq!(h.root.read_character_backpack(&authority, fence.character_id).await?.ok_or("recovered unchanged")?, after);
        assert!(restarted.resume_npc_bank(deps.actor, command).await.is_none());
        assert!(sqlx::query("UPDATE game_coin_exchange_receipts SET item_source=encode($1,'hex')::uuid WHERE command_id=9").bind(id(221).as_slice()).execute(&h.pool).await.is_err());
        drop(restarted);
        sqlx::raw_sql(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../apps/game-server/migrations/0336_item_coin_conversion.sql"))).execute(&h.pool).await?;
        eprintln!("POSTGRES_COMPLETED goldconvr");
        drop(owner); drop(authority); drop(seal);
        h.cleanup().await
    })
}

async fn lost_coin_acceptance(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    payload: &[u8],
) -> TestResult {
    use crate::durability::coin_exchange::CoinExchangeRequest;
    use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
    use crate::gameplay_transport::session_ingress::UseReceipt;
    use oteryn_gameplay_economy::coin_exchange::CoinExchange;
    use oteryn_protocol_oteryn::world_object::{UseDisposition, decode_use_result};

    seed(h, 0, "3031", 100, None, 0).await?;
    let fence = admitted.item_fence.ok_or("coin fence")?;
    let (stream, reference) = super::item_mutation_receipt::reserve(owner, &admitted, payload)?;
    let ingress = &owner.states.command_ingress;
    ingress.set_use_receipt(reference, Some(UseReceipt::Coin));
    let source = id(61);
    let request = CoinExchangeRequest {
        exchange: CoinExchange::GoldToPlatinum,
        amount: 1,
        npc_identity: source,
        npc_generation: 1,
        npc_key: "item-use".into(),
        catalogue_revision: 1,
        conversation_revision: 1,
    };
    let native = owner.active_generation.and_then(crate::content::ActiveGeneration::native_gameplay).ok_or("coin content")?;
    let content = NativeItemWeights(native).for_admission(owner);
    let coins = {
        let runtime = owner.runtime.lock().await;
        crate::gameplay_transport::npc_command::bank_coin_definitions(owner, &runtime)
            .map(|(gold, platinum, crystal)| [gold, platinum, crystal])
    };
    let permit = owner.optional_spell_lane_permit().await.ok_or("coin lane")?;
    let (_, stalled) = crate::durability::with_stalled_commit_response(owner.root.exchange_carried_coins(
        &permit, owner.character, owner.holder, fence, reference,
        Some(request), Some(source), Some(&content), coins, None,
    )).await;
    drop((permit, stream));
    assert!(stalled, "the acceptance COMMIT reached PostgreSQL");
    let result = || sqlx::query_scalar::<_, i16>("SELECT result FROM game_coin_exchange_receipts").fetch_one(&h.pool);
    assert_eq!(result().await?, 0);
    super::maintain_ready(&h.root).await?;
    let before = h.root.read_character_backpack(owner.character, fence.character_id).await?.ok_or("gold stack")?;
    assert_eq!(before.entries.len(), 1);
    assert_eq!(before.entries[0].item.quantity, 100);

    let (_, replay) = super::item_mutation_receipt::recover(owner, admitted, reference).await?;
    assert_eq!(decode_use_result(&replay).map_err(debug)?, UseDisposition::Committed);
    assert_eq!(result().await?, 1);
    let after = h.root.read_character_backpack(owner.character, fence.character_id).await?.ok_or("platinum stack")?;
    assert_eq!(after.entries.len(), 1);
    assert_eq!(after.entries[0].item.definition.production_key, "oteryn:item.tibia.i3035");
    assert_eq!(after.entries[0].item.quantity, 1);
    eprintln!("PG_MARKER coin acceptance finalized one exchange");
    Ok(())
}

async fn report_coin_use_failure(
    h: &Harness,
    command: crate::foundation::CommandRef,
    source: [u8; 16],
    commits: &crate::durability::coin_exchange::audit_commit_probe::Report,
    error: &dyn std::error::Error,
) {
    // One bounded, read-only snapshot after failure; never replay an unknown write.
    let game_session_id = command.game_session_id();
    let snapshot = sqlx::query_scalar::<_, serde_json::Value>(
        r#"SELECT jsonb_build_object(
         'receipt',(SELECT jsonb_build_object('transaction',r.transaction_id,'result',r.result,
          'source',r.item_source,'inputs',r.inputs,'outputs',r.outputs)
          FROM game_coin_exchange_receipts r WHERE r.game_session_id=encode($1,'hex')::uuid
           AND r.command_id=$2::text::numeric LIMIT 1),
         'source',(SELECT jsonb_build_object('quantity',i.quantity,'lifecycle',i.lifecycle,
          'last_transaction',i.last_transaction_id) FROM game_item_instances i
          WHERE i.item_instance_id=encode($3,'hex')::uuid LIMIT 1))"#,
    )
    .bind(game_session_id.as_bytes().as_slice())
    .bind(command.command_id().get().to_string())
    .bind(source.as_slice())
    .fetch_one(&h.pool);
    let retained = match tokio::time::timeout(std::time::Duration::from_secs(1), snapshot).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(format!("diagnostic query: {error}")),
        Err(_) => Err("diagnostic query deadline".into()),
    };
    eprintln!(
        "[DBG-audit-765f34] coin_command={} original_error={error} commits={commits:?} retained={retained:?}",
        command.command_id().get()
    );
}

#[test]
fn n5_coin_converter_postgres_charges_burn_toggle_and_tick() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| converter_scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "coin converter PostgreSQL thread panicked")??;
    Ok(())
}

/// Seed one main backpack holding `entries` (seed, key, quantity, stored charges).
async fn seed_converter_bag(h: &Harness, entries: &[(u8, &str, u32, Option<i32>)]) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for table in ["game_item_container_entries", "game_item_container_slots"] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE character_id=encode($1,'hex')::uuid"
        )))
        .bind(id(41).as_slice())
        .execute(&mut *tx)
        .await?;
    }
    let bag = entries.first().ok_or("bag")?.0.wrapping_sub(2);
    let item = |seed, key: &str, count| {
        crate::durability::item_fee_burn::test_support::item(seed, key, "definition-r1", count)
    };
    sqlx::raw_sql(sqlx::AssertSqlSafe(item(bag, "oteryn:item.tibia.i2854", 1)))
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)").bind(id(41).as_slice()).bind(id(bag).as_slice()).bind(id(42).as_slice()).bind(id(245).as_slice()).execute(&mut *tx).await?;
    for (ordinal, (seed, key, count, charges)) in entries.iter().enumerate() {
        sqlx::raw_sql(sqlx::AssertSqlSafe(item(*seed, key, *count)))
            .execute(&mut *tx)
            .await?;
        if let Some(charges) = charges {
            sqlx::query("INSERT INTO game_item_timed_states(item_instance_id,charges,state_revision) VALUES(encode($1,'hex')::uuid,$2,1)").bind(id(*seed).as_slice()).bind(charges).execute(&mut *tx).await?;
        }
        sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5::bigint,encode($6,'hex')::uuid)").bind(id(41).as_slice()).bind(id(bag).as_slice()).bind(id(*seed).as_slice()).bind(id(42).as_slice()).bind(i64::try_from(ordinal + 1)?).bind(id(246).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Replace the carried bag while retaining an already-created converter in custody.
async fn reseat_converter_bag(
    h: &Harness,
    converter: u8,
    entry: (u8, &str, u32),
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for table in ["game_item_container_entries", "game_item_container_slots"] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE character_id=encode($1,'hex')::uuid"
        )))
        .bind(id(41).as_slice())
        .execute(&mut *tx)
        .await?;
    }
    let bag = entry.0.wrapping_sub(2);
    let item = |seed, key: &str, count| {
        crate::durability::item_fee_burn::test_support::item(seed, key, "definition-r1", count)
    };
    sqlx::raw_sql(sqlx::AssertSqlSafe(item(
        bag,
        "oteryn:item.tibia.i2854",
        1,
    )))
    .execute(&mut *tx)
    .await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(item(entry.0, entry.1, entry.2)))
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(bag).as_slice()).bind(id(42).as_slice()).bind(id(245).as_slice()).execute(&mut *tx).await?;
    for (ordinal, seed) in [converter, entry.0].into_iter().enumerate() {
        sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5::bigint,encode($6,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(bag).as_slice()).bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(i64::try_from(ordinal + 1)?).bind(id(246).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn converter_row(h: &Harness, seed: u8) -> TestResult<(String, i16, Option<i32>)> {
    let row: (String, i16, Option<i32>) = sqlx::query_as("SELECT i.definition_production_key,i.lifecycle,t.charges FROM game_item_instances i LEFT JOIN game_item_timed_states t USING(item_instance_id) WHERE i.item_instance_id=encode($1,'hex')::uuid").bind(id(seed).as_slice()).fetch_one(&h.pool).await?;
    Ok(row)
}

fn converter_scenario() -> TestResult {
    use crate::gameplay_transport::item_view::ItemKey;
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "coin_converter", true, false).await?;
        eprintln!("POSTGRES_STARTED goldconv2");
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active")?;
        let channel_pin = ChannelContentPin::from_activation(world, pin.activation_sequence(), pin.identity().server_artifact_digest(), pin.identity().client_artifact_digest(), pin.frame_binding().digest(), pin.qualified_room().map_revision_digest(), (2, 0, 7));
        let deps = Dependencies::with_content(channel_pin, crate::content::qualify_native_entry_room(world).map_err(debug)?, crate::spell::cast::v1_spell_book().map_err(debug)?)?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        deps.initialize(&owner).await;
        deps.runtime.lock().await.initialize_first_entry_position(deps.actor).map_err(debug)?;
        let session = deps.admitted.game_session_id;
        let fence = owner.current_quest_fence(session).await.map_err(|_| "fence")?.ok_or("fence")?.item_fence();
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING").bind(id(41).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        let command = |command_id| UseCommand { game_session_id: session, command_id, item_fence: Some(fence) };
        let gold = "oteryn:item.tibia.i3031";
        let platinum = "oteryn:item.tibia.i3035";

        // gold_converter.lua L17-36: a fresh converter spends one of its 500 charges.
        seed_converter_bag(&h, &[(162, "oteryn:item.tibia.i23722", 1, None), (164, gold, 100, None)]).await?;
        let converted = {
            // Contend after replay lookup, at the fresh conversion's second lane acquisition.
            let barrier = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
            let conversion = crate::gameplay_transport::coin_use::CONVERTER_COMMIT_LANE_BARRIER
                .scope(
                    Arc::clone(&barrier),
                    owner.use_gold_converter(
                        deps.actor,
                        command(1),
                        ItemKey::Instance(id(162)),
                        ItemKey::Instance(id(164)),
                    ),
                );
            tokio::pin!(conversion);
            tokio::select! {
                () = barrier.0.notified() => {}
                result = &mut conversion => return Err(format!("conversion ended before lane contention: {result:?}").into()),
            }
            let permit = owner
                .optional_spell_lane_permit()
                .await
                .ok_or("competing checkpoint lane")?;
            barrier.1.notify_one();
            // A cooperative yield must not masquerade as waiting for the occupied lane.
            let polled = {
                let mut waiting = std::pin::pin!(tokio::task::unconstrained(conversion.as_mut()));
                std::future::poll_fn(|cx| {
                    std::task::Poll::Ready(std::future::Future::poll(waiting.as_mut(), cx))
                })
                .await
            };
            assert!(
                polled.is_pending(),
                "conversion must wait for the occupied spell lane"
            );
            assert!(
                deps.runtime.try_lock().is_ok(),
                "a converter waiting for the lane must leave runtime available to its owner"
            );
            drop(permit);
            conversion.await.ok_or("gold converter")?.map_err(|_| "unknown converter outcome")?
        };
        assert_eq!(converted.disposition, UseDisposition::Committed);
        assert_eq!(converter_row(&h, 162).await?, ("oteryn:item.tibia.i23722".into(), 1, Some(499)));
        assert_eq!(quantity(&h, "3035").await?, 1);
        let replay = owner.use_gold_converter(deps.actor, command(1), ItemKey::Instance(id(162)), ItemKey::Instance(id(164))).await.ok_or("replay")?.map_err(|_| "unknown converter outcome")?;
        assert_eq!(replay.disposition, UseDisposition::Committed);
        assert_eq!(converter_row(&h, 162).await?.2, Some(499));
        // A plain use needs a coin target and spends nothing.
        let plain = owner.use_item_completion(deps.actor, command(2), ItemKey::Instance(id(162))).await.ok_or("plain use")?;
        assert_eq!(plain.disposition, UseDisposition::NotPossible);
        assert_eq!(converter_row(&h, 162).await?.2, Some(499));

        // The temporary converter burns with its last charge, together with the conversion.
        seed_converter_bag(&h, &[(168, "oteryn:item.tibia.i25719", 1, Some(1)), (170, gold, 100, None)]).await?;
        let last = owner.use_gold_converter(deps.actor, command(3), ItemKey::Instance(id(168)), ItemKey::Instance(id(170))).await.ok_or("last charge")?.map_err(|_| "unknown converter outcome")?;
        assert_eq!(last.disposition, UseDisposition::Committed);
        let (_, lifecycle, charges) = converter_row(&h, 168).await?;
        // The expiry retires the item in place; its last checkpoint row is never rewritten.
        assert_eq!(lifecycle, 2);
        assert_eq!(charges, Some(1));
        assert_eq!(quantity(&h, "3035").await?, 1);
        assert_eq!(quantity(&h, "3031").await?, 0);
        // A spent converter cannot convert again under a new command.
        seed_converter_bag(&h, &[(174, gold, 100, None), (176, "oteryn:item.tibia.i23722", 1, None)]).await?;
        assert!(owner.use_gold_converter(deps.actor, command(4), ItemKey::Instance(id(168)), ItemKey::Instance(id(174))).await.is_none());
        assert_eq!(quantity(&h, "3031").await?, 100);

        // magic_gold_converter.lua L10-21: use switches the converter on, replay does not flip it.
        seed_converter_bag(&h, &[(180, "oteryn:item.tibia.i28525", 1, None), (182, gold, 100, None), (184, platinum, 99, None)]).await?;
        let on = owner.use_item_completion(deps.actor, command(5), ItemKey::Instance(id(180))).await.ok_or("switch on")?;
        assert_eq!(on.disposition, UseDisposition::Committed);
        assert_eq!(converter_row(&h, 180).await?, ("oteryn:item.tibia.i28526".into(), 1, Some(500)));
        assert!(owner.states.timed_items.magic_converters.lock().await.contains_key(&session));
        let replay = owner.use_item_completion(deps.actor, command(5), ItemKey::Instance(id(180))).await.ok_or("switch replay")?;
        assert_eq!(replay.disposition, UseDisposition::Committed);
        assert_eq!(converter_row(&h, 180).await?.0, "oteryn:item.tibia.i28526");
        assert_eq!(quantity(&h, "3031").await?, 100);

        // L23-55: the owner tick upgrades a carried 100-stack and spends one durable charge.
        owner.states.tutorial_sessions.take_inventory_changed(session);
        // The answer to its commit is lost: the coins are changed and nobody knows it yet.
        let (kept, lost) = crate::durability::coin_exchange::with_stalled_coin_finalization(owner.tick_magic_converter(session)).await;
        assert!(kept && lost);
        assert!(!owner.states.tutorial_sessions.take_inventory_changed(session));
        assert_eq!(quantity(&h, "3031").await?, 0);
        assert_eq!(quantity(&h, "3035").await?, 100);
        // The next tick settles that upgrade and does not take the platinum under its receipt.
        owner.root.await_ready().await?;
        assert!(owner.tick_magic_converter(session).await);
        assert!(owner.states.tutorial_sessions.take_inventory_changed(session));
        assert_eq!(quantity(&h, "3031").await?, 0);
        assert_eq!(quantity(&h, "3035").await?, 100);
        assert_eq!(converter_row(&h, 180).await?.2, Some(499));
        assert!(owner.tick_magic_converter(session).await);
        assert_eq!(quantity(&h, "3035").await?, 0);
        assert_eq!(quantity(&h, "3043").await?, 1);
        assert_eq!(converter_row(&h, 180).await?.2, Some(498));
        assert!(owner.states.tutorial_sessions.take_inventory_changed(session));
        assert!(owner.tick_magic_converter(session).await);
        assert_eq!(converter_row(&h, 180).await?.2, Some(498));
        assert!(!owner.states.tutorial_sessions.take_inventory_changed(session));

        // Switching off keeps the charges and stops the owner tick.
        let off = owner.use_item_completion(deps.actor, command(6), ItemKey::Instance(id(180))).await.ok_or("switch off")?;
        assert_eq!(off.disposition, UseDisposition::Committed);
        assert_eq!(converter_row(&h, 180).await?, ("oteryn:item.tibia.i28525".into(), 1, Some(498)));
        assert!(!owner.states.timed_items.magic_converters.lock().await.contains_key(&session));
        // Targeted USE with a surviving carried coin owns the same toggle receipt in both directions.
        reseat_converter_bag(&h, 180, (188, platinum, 1)).await?;
        let targeted_on = owner.use_gold_converter(deps.actor, command(7), ItemKey::Instance(id(180)), ItemKey::Instance(id(188))).await.ok_or("targeted switch on")?.map_err(|_| "unknown targeted switch-on outcome")?;
        assert_eq!(targeted_on.disposition, UseDisposition::Committed);
        assert_eq!(converter_row(&h, 180).await?.0, "oteryn:item.tibia.i28526");
        assert!(owner.states.timed_items.magic_converters.lock().await.contains_key(&session));
        let targeted_off = owner.use_gold_converter(deps.actor, command(8), ItemKey::Instance(id(180)), ItemKey::Instance(id(188))).await.ok_or("targeted switch off")?.map_err(|_| "unknown targeted switch-off outcome")?;
        assert_eq!(targeted_off.disposition, UseDisposition::Committed);
        assert_eq!(converter_row(&h, 180).await?.0, "oteryn:item.tibia.i28525");
        assert!(!owner.states.timed_items.magic_converters.lock().await.contains_key(&session));
        for command_id in 5..=8 {
            let transaction = crate::gameplay_transport::npc_trade_command::derived(
                b"oteryn:magic-converter-toggle:v1",
                session,
                command_id,
            );
            let journals: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_item_timed_state_writes \
                 WHERE transaction_id=encode($1,'hex')::uuid AND cause=9",
            )
            .bind(transaction.as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(journals, 1, "command {command_id} toggle journal");
        }
        // A switch cannot alter charges outside its own arm.
        assert!(sqlx::query("UPDATE game_item_timed_states SET charges=500 WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(180).as_slice()).execute(&h.pool).await.is_err());
        eprintln!("POSTGRES_COMPLETED goldconv2");
        drop(owner); drop(authority); drop(seal);
        h.cleanup().await
    })
}

#[test]
fn coin_converter_unknown_commit_does_not_decline_ownership() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new().stack_size(64 << 20)
        .spawn(|| converter_unknown_scenario(false).and_then(|()| converter_unknown_scenario(true)).map_err(|error| error.to_string()))?
        .join().map_err(|_| "converter unknown scenario panicked")?
        .map_err(Into::into)
}

fn converter_wire_map(
    world: crate::foundation::WorldId,
    channel: crate::foundation::ChannelId,
    index: &crate::content::item_ref::ItemDefinitionIndex,
    static_coin: &str,
) -> TestResult<crate::map::boot::BundleWorld> {
    use crate::map::boot::{self, BootPins};

    let bag = "oteryn:item.tibia.i2854";
    let bag_ref = index.definition_ref("Item", bag, "definition-r1").ok_or("bag ref")?;
    let static_ref = index.definition_ref("Item", static_coin, "definition-r1").ok_or("map coin ref")?;
    let (bytes, pins) = boot::tests::bundle_with_item_ids(
        (bag, bag_ref.get() - 1),
        (static_coin, static_ref.get() - 1),
    );
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    boot::boot(
        &bytes,
        &BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: crate::map::overlay::TilePos { x: 2, y: 0, floor: -7 },
        },
        world,
        channel,
        |key| Some(crate::map::facts::ItemDefinition {
            reference: index.definition_ref("Item", key, "definition-r1")?,
            solid: Some(false),
            blocks_projectile: false,
            pickupable: true,
            door: false,
        }),
    )
    .map_err(debug)
}

fn converter_unknown_scenario(gold_conversion: bool) -> TestResult {
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::FirstEntryOutcome;
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
    };
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "coin_converter_unknown", true, false).await?;
        eprintln!("POSTGRES_STARTED goldconv2");
        let recovery_source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
        super::house_transfer_fixtures::prepare_owned_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("item index")?;
        let tool_key = if gold_conversion { "oteryn:item.tibia.i23722" } else { "oteryn:item.tibia.i28525" };
        let converter = index
            .definition_ref("Item", tool_key, "definition-r1")
            .ok_or("converter ref")?;
        let magic_active = index
            .definition_ref("Item", "oteryn:item.tibia.i28526", "definition-r1")
            .ok_or("active magic converter ref")?;
        let platinum_key = "oteryn:item.tibia.i3035";
        let platinum = index
            .definition_ref("Item", platinum_key, "definition-r1")
            .ok_or("platinum ref")?;
        // Keep the static map coin distinct from the carried target.
        let gold = "oteryn:item.tibia.i3031";
        let gold_ref = index.definition_ref("Item", gold, "definition-r1").ok_or("gold ref")?;
        let static_coin = if gold_conversion { platinum_key } else { gold };
        let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
        let map = converter_wire_map(world, channel, index, static_coin)?;
        let room = pin.qualified_room().clone();
        let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            room.map_revision_digest(),
            (2, 0, 7),
        );
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &recovery_source.evidence;
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        let (coin_key, coin_ref, coin_count) = if gold_conversion { (gold, gold_ref, 100) } else { (platinum_key, platinum, 1) };
        seed_converter_bag(
            &h,
            &[(162, tool_key, 1, None), (164, coin_key, coin_count, None)],
        )
        .await?;
        deps.initialize(&owner).await;
        let session = deps.admitted.game_session_id;
        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?;
        {
            let mut runtime = deps.runtime.lock().await;
            runtime.initialize_first_entry_position(deps.actor).map_err(debug)?;
            runtime
                .bind_attacker_lease(deps.actor, session, current.current_character_lease())
                .map_err(debug)?;
        }
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING").bind(id(41).as_slice()).execute(&h.pool).await?;
        super::tutorial_vitals_fixture::publish_native_activation(&h, &pin).await?;
        let dummy = std::num::NonZeroU64::MIN;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(dummy),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Item(dummy)),
            use_with_position: None,
        })
        .map_err(debug)?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 12, 14, 15, 18, 171],
        )
        .ok_or("converter capabilities")?;
        let (lost, actual) = if gold_conversion {
            crate::durability::coin_exchange::gold_conversion_fault::post_commit_unknown(
                super::rust_lottery_fixtures::exchange_targeted_lost_ack(
                    &owner, admitted, 1, &payload, Some(converter), Some(coin_ref),
                ),
            ).await?
        } else {
            super::rust_lottery_fixtures::exchange_magic_toggle_lost_ack(
                &owner, admitted, 1, &payload, [converter, magic_active], Some(coin_ref),
            ).await?
        };
        let expected: (String, i16, Option<i32>) = if gold_conversion {
            (tool_key.into(), 1, Some(499))
        } else {
            ("oteryn:item.tibia.i28526".into(), 1, Some(500))
        };
        let reference = crate::foundation::CommandRef::new(
            session,
            crate::foundation::CommandId::new(1).map_err(debug)?,
        );
        let ingress = &owner.states.command_ingress;
        assert!(ingress.pending_reconciliation(reference));
        assert_eq!(
            converter_row(&h, 162).await?,
            expected,
            "the converter must commit before its acknowledgement is lost"
        );
        eprintln!("COIN_CONVERTER_ACK_LOST");
        owner.root.await_ready().await?;
        assert_eq!(
            owner
                .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
                .await,
            crate::gameplay_transport::connection::ControlLossResult::Recorded
        );
        let last_sequence = lost.continuity.server_sequence;
        let (resumed, replay) = super::item_mutation_receipt::resume_replay_command(
            &owner,
            lost,
            reference,
            oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
            &actual,
            last_sequence,
        )
        .await?;
        assert_eq!(
            oteryn_protocol_oteryn::world_object::decode_use_result(&replay).map_err(debug)?,
            UseDisposition::Committed
        );
        assert_eq!(converter_row(&h, 162).await?, expected);
        assert_eq!(resumed.continuity.next_command_id, reference.command_id().get() + 1);
        assert!(!ingress.pending_reconciliation(reference));
        assert_eq!(quantity(&h, "3031").await?, 0);
        assert_eq!(quantity(&h, "3035").await?, 1);
        if gold_conversion {
            assert_eq!(sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM game_coin_exchange_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=1 AND result=1",
            ).bind(session.as_bytes().as_slice()).fetch_one(&h.pool).await?, 1);
            eprintln!("GOLD_CONVERTER_UNKNOWN_OK disposition=DuplicateReplay charges=499 gold=0 platinum=1");
        } else {
            let transaction = crate::gameplay_transport::npc_trade_command::derived(
                b"oteryn:magic-converter-toggle:v1",
                session,
                reference.command_id().get(),
            );
            let journals: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_item_timed_state_writes \
                 WHERE transaction_id=encode($1,'hex')::uuid AND cause=9",
            )
            .bind(transaction.as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(journals, 1);
            eprintln!("COIN_CONVERTER_UNKNOWN_OK disposition=DuplicateReplay definition=i28526 journal=once");
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

#[test]
fn n5_magic_converter_plain_and_targeted_toggles_use_live_wire_handles() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| magic_converter_wire_scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "magic converter wire scenario panicked")??;
    Ok(())
}

fn magic_converter_wire_scenario() -> TestResult {
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::FirstEntryOutcome;
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
    };
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "magic_converter_wire", true, false).await?;
        let recovery_source =
            super::house_transfer_fixtures::RecoverySource::start(&h).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("item index")?;
        let magic_inactive = index
            .definition_ref("Item", "oteryn:item.tibia.i28525", "definition-r1")
            .ok_or("magic converter ref")?;
        let magic_active = index
            .definition_ref("Item", "oteryn:item.tibia.i28526", "definition-r1")
            .ok_or("active magic converter ref")?;
        let platinum = index
            .definition_ref("Item", "oteryn:item.tibia.i3035", "definition-r1")
            .ok_or("platinum ref")?;
        // A bundle World offers plain and targeted USE. Its map coin has a
        // different definition so the client must select the platinum from inventory.
        let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
        let map = converter_wire_map(world, channel, index, "oteryn:item.tibia.i3031")?;
        let room = pin.qualified_room().clone();
        let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
        let channel_pin = ChannelContentPin::from_activation(
            world, pin.activation_sequence(), pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(), pin.frame_binding().digest(),
            room.map_revision_digest(), (2, 0, 7),
        );
        let deps = Dependencies::with_content(
            channel_pin, room, crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &recovery_source.evidence;
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        seed_converter_bag(&h, &[(180, "oteryn:item.tibia.i28525", 1, None), (184, "oteryn:item.tibia.i3035", 99, None)]).await?;
        super::initialize_positioned_actor_with_lease(&owner, &deps).await?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING").bind(id(41).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        let dummy = std::num::NonZeroU64::MIN;
        let plain = encode_item_use_intent(&UseIntent { target: UseTarget::Item(dummy), use_with: None, use_with_map_item: None, use_with_position: None }).map_err(debug)?;
        let targeted = encode_item_use_intent(&UseIntent { target: UseTarget::Item(dummy), use_with: None, use_with_map_item: Some(MapUseTarget::Item(dummy)), use_with_position: None }).map_err(debug)?;
        let session = deps.admitted.game_session_id;
        let fence = owner.current_quest_fence(session).await.map_err(|_| "fence")?.ok_or("fence")?.item_fence();
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 12, 14, 15, 18, 171],
        )
        .ok_or("capabilities")?;
        for capability in [
            oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
            oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
            oteryn_protocol_oteryn::coin_conversion::CAPABILITY_COIN_CONVERSION_V1,
        ] {
            assert!(admitted.continuity.selected_capabilities.contains(capability));
        }
        for (command, wire, target, enabled) in [
            (1, plain.as_slice(), None, true),
            (2, plain.as_slice(), None, false),
            (3, targeted.as_slice(), Some(platinum), true),
            (4, targeted.as_slice(), Some(platinum), false),
        ] {
            let (lost, actual) =
                super::rust_lottery_fixtures::exchange_magic_toggle_lost_ack(
                    &owner,
                    admitted,
                    command,
                    wire,
                    [magic_inactive, magic_active],
                    target,
                )
                .await?;
            let last_sequence = lost.continuity.server_sequence;
            let reference = crate::foundation::CommandRef::new(
                session,
                crate::foundation::CommandId::new(command).map_err(debug)?,
            );
            owner.root.await_ready().await?;
            assert_eq!(
                owner
                    .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
                    .await,
                crate::gameplay_transport::connection::ControlLossResult::Recorded
            );
            let (next, replay) = super::item_mutation_receipt::resume_replay_command(
                &owner,
                lost,
                reference,
                oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
                &actual,
                last_sequence,
            )
            .await?;
            let result = oteryn_protocol_oteryn::world_object::decode_use_result(&replay)
                .map_err(debug)?;
            assert_eq!(result, UseDisposition::Committed);
            admitted = next;
            let expected_definition = if enabled {
                "oteryn:item.tibia.i28526"
            } else {
                "oteryn:item.tibia.i28525"
            };
            assert_eq!(converter_row(&h, 180).await?.0, expected_definition);
            assert_eq!(converter_row(&h, 180).await?.2, Some(500));
            assert_eq!(
                owner.states.timed_items.magic_converters.lock().await.contains_key(&admitted.game_session_id),
                enabled,
                "command {command} clock state",
            );
        }
        assert_eq!(converter_row(&h, 180).await?, ("oteryn:item.tibia.i28525".into(), 1, Some(500)));
        for command_id in [1, 2, 3, 4] {
            let transaction = crate::gameplay_transport::npc_trade_command::derived(
                b"oteryn:magic-converter-toggle:v1",
                session,
                command_id,
            );
            let journals: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_timed_state_writes WHERE transaction_id=encode($1,'hex')::uuid AND cause=9").bind(transaction.as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(journals, 1, "command {command_id} toggle journal");
        }
        assert_eq!(quantity(&h, "3035").await?, 99, "target coin is live, not consumed");
        drop(owner); drop(authority); drop(seal);
        h.cleanup().await
    })
}
