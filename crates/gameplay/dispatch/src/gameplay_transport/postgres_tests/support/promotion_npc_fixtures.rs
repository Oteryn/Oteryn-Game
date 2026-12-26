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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Check {
    Source,
    Capacity,
    Atelier,
}

pub(super) fn run_source_promotion_scenario(npc_stem: &'static str) -> TestResult {
    run_promotion(npc_stem, Check::Source)
}

pub(super) fn run_capacity_promotion_scenario() -> TestResult {
    run_promotion("eremo", Check::Capacity)
}

pub(super) fn run_atelier_promotion_scenario() -> TestResult {
    run_promotion("eremo", Check::Atelier)
}

fn run_promotion(npc_stem: &'static str, check: Check) -> TestResult {
    run(async |admin| {
        reset();
        // Compile content before opening the admission holder; cold Native setup can exceed
        // the holder's idle lifetime on a contended CI worker.
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let h = Harness::create_with_admission_seed(admin, "promotion_npc", true, false).await?;
        eprintln!("POSTGRES_STARTED PREM-2b+PREM-5 promotion_npc source_npc={npc_stem}");
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let active = controller.active().ok_or("active content")?;
        let policy = active
            .native_gameplay()
            .and_then(|native| native.progression())
            .ok_or("production progression")?
            .policy_for("profile-1", "ruleset-1", "content-1")
            .map_err(debug)?;
        let progression =
            crate::gameplay_transport::SessionProgressionBinding::from_content(policy);
        let initial_experience = progression.policy.thresholds[119].minimum_experience.get() + 10;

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
        let (consumer, clock, activation, proof) = purchase_fixture::current(id(40));
        let check_atelier = check == Check::Atelier;
        if check_atelier {
            h.root
                .latch_premium_activation(
                    &activation.activation_id,
                    activation.switch_over_us,
                    activation.switch_over_us + 60_000_000,
                )
                .await
                .map_err(debug)?;
            super::atelier_fixtures::fixture::eligible(&h.pool).await?;
        }
        let coordinator = SpellPremiumCoordinator::new(
            consumer.clone(),
            Some(clock),
            check_atelier.then(|| activation.clone()),
            Some(h.root.clone()),
        );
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
                            key: format!("oteryn:npc.{npc_stem}"),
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
        // This scenario adds the purchase's level and purse to the existing admission fixture.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        // The Atelier fixture has already earned an eligible level through the progression owner.
        if !check_atelier {
            sqlx::query("UPDATE game_character_progression_state SET level=120,total_experience=$2,simulation_revision=$3,evidence_revision=$4,declaration_revision=$5,policy_revision=$6,reward_revision=$7 WHERE character_id=encode($1,'hex')::uuid")
                .bind(id(41).as_slice()).bind(initial_experience).bind(&progression.context.simulation).bind(&progression.context.evidence).bind(&progression.context.declaration).bind(&progression.policy_revision).bind(&progression.reward_revision).execute(&mut *tx).await?;
        }
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "{}{}",
            crate::durability::item_fee_burn::test_support::item(
                70,
                "oteryn:item.tibia.i2854",
                "definition-r1",
                1
            ),
            crate::durability::item_fee_burn::test_support::item(
                72,
                "oteryn:item.tibia.i3043",
                "definition-r1",
                5
            ),
        )))
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(42).as_slice()).bind(id(74).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($5,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(72).as_slice()).bind(id(42).as_slice()).bind(id(75).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|_| "current session fence")?
            .ok_or("active fence")?
            .item_fence();
        if check == Check::Capacity {
            // Serving refreshes the PvP locks, which needs the admitted Character lease.
            dependencies.bind_lease(fence).await?;
            let publication =
                Box::pin(publish_promotion_capacity(&owner, &dependencies, npc, fence)).await;
            assert!(
                h.root.read_promotion_for_session(&authority, &h.node, fence)
                    .await.map_err(debug)?,
                "the NPC confirmation committed promotion"
            );
            publication?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        let atelier_session = if check_atelier {
            let data = oteryn_gameplay_progression::wheel_gem_data::WheelGemData::embedded()
                .map_err(debug)?;
            owner.wheel_ruleset = Some(Arc::new(
                crate::durability::character_wheel::WheelRuleset::from_catalogue(
                    data.revision(),
                    data.wheel(),
                )
                .map_err(debug)?,
            ));
            let (current, _) =
                crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                    .current_session_at(session)
                    .await?;
            dependencies
                .runtime
                .lock()
                .await
                .bind_attacker_lease(
                    dependencies.actor,
                    session,
                    current.current_character_lease(),
                )
                .map_err(debug)?;
            let mut admitted = dependencies.admitted;
            admitted.item_fence = Some(fence);
            admitted.continuity.selected_capabilities =
                crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                    crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &[
                        oteryn_protocol_oteryn::atelier::CAPABILITY_WHEEL_ALLOCATION_V1,
                        oteryn_protocol_oteryn::atelier::v2::CAPABILITY_GEM_ATELIER_V2,
                    ],
                )
                .ok_or("Atelier capability selection")?;
            owner.admit_wheel_session(session).await;
            assert!(atelier_query(&owner, admitted).await?.refused);
            Some(admitted)
        } else {
            None
        };
        // Greetings, prompt, and confirmation are all real NPC_TALK dispatches.
        let greeting = if npc_stem == "king_tibianus" {
            "Hail King"
        } else {
            "hi"
        };
        for (command_id, text) in [(1, greeting), (2, "promotion"), (3, "yes")] {
            let outcome = owner
                .npc_talk(
                    dependencies.actor,
                    UseCommand {
                        game_session_id: session,
                        command_id,
                        item_fence: Some(fence),
                    },
                    NpcTalkIntent {
                        npc_actor: npc,
                        text: text.into(),
                    },
                )
                .await;
            assert!(!outcome.unknown, "{text}: unknown outcome");
            assert_eq!(outcome.disposition, NpcIntentDisposition::Ok, "{text}");
            if text == "Hail King" {
                let conversation = outcome
                    .conversation
                    .as_ref()
                    .ok_or("King's greeting absent")?;
                assert_eq!(conversation.lines, ["I greet thee, my loyal subject."]);
            }
            if text == "yes" {
                assert!(
                    outcome.inventory_changed,
                    "disposition={:?}",
                    outcome.disposition
                );
            }
        }
        let promoted = owner
            .root
            .read_promotion_for_session(&authority, &h.node, fence)
            .await
            .map_err(debug)?;
        assert!(promoted);
        let atelier_reply = if let Some(admitted) = atelier_session {
            let reply = atelier_query(&owner, admitted).await?;
            assert!(
                !reply.refused,
                "Atelier v2 must open immediately after promotion"
            );
            assert!(reply.revision > 0);
            assert!(!reply.gems.is_empty());
            assert_eq!(
                owner
                    .states
                    .atelier_sessions
                    .lock()
                    .map_err(debug)?
                    .get(&session)
                    .and_then(Option::as_ref)
                    .map(|state| state.revision),
                Some(reply.revision),
            );
            Some((admitted, reply))
        } else {
            None
        };
        let replay = owner
            .resume_npc_bank(
                dependencies.actor,
                UseCommand {
                    game_session_id: session,
                    command_id: 3,
                    item_fence: Some(fence),
                },
            )
            .await
            .ok_or("retained purchase")?;
        assert!(replay.inventory_changed);
        let counts:(i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM game_character_npc_purchase_receipts),(SELECT count(*) FROM game_item_fee_burns)").fetch_one(&h.pool).await?;
        assert_eq!(counts, (1, 1));
        let coins:i64=sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(72).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(coins, 3);
        if let Some((admitted, reply)) = atelier_reply {
            // A rebuilt owner re-admits the same Character and reads the one GEM_INIT state.
            let mut rebuilt = dependencies.owner(&h, &authority);
            rebuilt.wheel_ruleset = owner.wheel_ruleset.clone();
            rebuilt.premium_coordinator = Some(&coordinator);
            rebuilt.admit_wheel_session(session).await;
            assert_eq!(atelier_query(&rebuilt, admitted).await?, reply);
            let initializations: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_character_atelier_receipts WHERE kind='GEM_INIT'",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(initializations, 1);
            drop(rebuilt);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if npc_stem != "eremo" {
            // New source promotion givers use the same permanent effect, fee and replay path.
            // Eremo's existing blessing, login and death assertions below remain unchanged.
            let binding: (String, String) = sqlx::query_as(
                "SELECT npc_key,service_key FROM game_character_npc_purchase_receipts",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(
                binding,
                (
                    format!("oteryn:npc.{npc_stem}"),
                    format!("oteryn:service.promotion.{npc_stem}")
                )
            );
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        // Before delivery the promotion exception is available, while blessing stays closed.
        tokio::time::sleep(std::time::Duration::from_millis(1050)).await;
        for (command_id, text) in [(4, "blessing"), (5, "yes")] {
            let outcome = owner
                .npc_talk(
                    dependencies.actor,
                    UseCommand {
                        game_session_id: session,
                        command_id,
                        item_fence: Some(fence),
                    },
                    NpcTalkIntent {
                        npc_actor: npc,
                        text: text.into(),
                    },
                )
                .await;
            assert!(!outcome.unknown);
            assert!(!outcome.inventory_changed);
        }
        // Activation is the production latch owner; the second coordinator reads the same row.
        h.root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        let current = SpellPremiumCoordinator::new(
            consumer.clone(),
            Some(purchase_fixture::current(id(40)).1),
            Some(activation),
            Some(h.root.clone()),
        );
        owner.premium_coordinator = Some(&current);
        owner.admit_promotion(session, None).await.map_err(debug)?;
        assert_eq!(
            owner
                .states
                .premium_sessions
                .lock()
                .map_err(debug)?
                .1
                .get(&session),
            Some(&true)
        );
        // Display was admitted once; losing entitlement cannot erase permanent promotion.
        consumer.release(id(40));
        assert_eq!(
            owner
                .states
                .premium_sessions
                .lock()
                .map_err(debug)?
                .1
                .get(&session),
            Some(&true)
        );
        // Re-admission projects the current entitlement rather than retaining the old display.
        owner.admit_promotion(session, None).await.map_err(debug)?;
        assert_eq!(
            owner
                .states
                .premium_sessions
                .lock()
                .map_err(debug)?
                .1
                .get(&session),
            Some(&false)
        );
        assert!(
            owner
                .root
                .read_promotion_for_session(&authority, &h.node, fence)
                .await
                .map_err(debug)?
        );
        consumer.prove_for_test(proof.clone());
        owner.admit_promotion(session, None).await.map_err(debug)?;
        assert_eq!(
            owner
                .states
                .premium_sessions
                .lock()
                .map_err(debug)?
                .1
                .get(&session),
            Some(&true)
        );
        // Fund the Bank through its existing production deposit writer before unequipping.
        let (gold, platinum, crystal) = {
            let runtime = dependencies.runtime.lock().await;
            crate::gameplay_transport::npc_command::bank_coin_definitions(&owner, &runtime)
                .ok_or("coin definitions")?
        };
        let backpack = owner
            .root
            .read_character_backpack(&authority, fence.character_id)
            .await
            .map_err(debug)?
            .ok_or("backpack")?;
        let facts = crate::gameplay_transport::item_ref_admission::generation_item_facts(
            active.native_gameplay().ok_or("native")?,
            &backpack.backpack.definition,
        )
        .map_err(debug)?;
        let request = crate::gameplay_transport::npc_command::bank_request(
            &crate::gameplay_transport::bank_npc::BankNpcOperation::Deposit(30_000),
            Some(crate::durability::bank::BankCoinFacts {
                gold,
                platinum,
                crystal,
                backpack: facts,
            }),
            session,
            10,
        )
        .ok_or("Bank request")?;
        let crate::durability::bank::BankRequest::Deposit(request) = request else {
            return Err("deposit request".into());
        };
        owner
            .root
            .bank_deposit(&authority, &h.node, fence, request)
            .await
            .map_err(debug)?;
        // No backpack is a supported bank-only fee. Its absence is transaction-bound.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "DELETE FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT (id) DO NOTHING")
            .execute(&h.pool)
            .await?;
        tokio::time::sleep(std::time::Duration::from_millis(1050)).await;
        const WISDOM_OFFER: &str =
            "Would you like to receive that protection for a sacrifice of 20000 gold, child?";
        for (command_id, text) in [(6, "wisdom"), (7, "yes")] {
            let talk = owner.npc_talk(
                dependencies.actor,
                UseCommand {
                    game_session_id: session,
                    command_id,
                    item_fence: Some(fence),
                },
                NpcTalkIntent {
                    npc_actor: npc,
                    text: text.into(),
                },
            );
            let outcome = if text == "yes" {
                // The holder stays busy past the whole command window. The purchase waits for
                // it without the Channel's lane and still completes.
                let gate = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
                let at_commit = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
                let busy = async {
                    gate.0.notified().await;
                    let held = crate::gameplay_transport::fixture_checkout(
                        h.root.checkout_semantic_pass(),
                    )?;
                    gate.1.notify_one();
                    tokio::time::sleep(std::time::Duration::from_millis(2_000)).await;
                    assert!(owner.spell_lane.try_acquire().is_some());
                    held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                    // Another owner has the holder when the write starts. The purchase queues
                    // for it, again without the lane, instead of ending after one short try.
                    at_commit.0.notified().await;
                    let held = crate::gameplay_transport::fixture_checkout(
                        h.root.checkout_semantic_pass(),
                    )?;
                    at_commit.1.notify_one();
                    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                    assert!(owner.spell_lane.try_acquire().is_some());
                    held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                    TestResult::Ok(())
                };
                let (outcome, held) = tokio::join!(
                    crate::gameplay_transport::npc_command::PREMIUM_PURCHASE_COMMIT.scope(
                        Arc::clone(&at_commit),
                        crate::gameplay_transport::npc_command::PREMIUM_PURCHASE_READS
                            .scope(Arc::clone(&gate), talk)
                    ),
                    busy
                );
                held?;
                outcome
            } else {
                talk.await
            };
            if text == "wisdom" {
                assert_eq!(
                    outcome
                        .conversation
                        .map(|reply| reply.lines)
                        .unwrap_or_default(),
                    [WISDOM_OFFER],
                    "Eremo's offer for {text}"
                );
            }
            assert!(!outcome.unknown, "disposition={:?}", outcome.disposition);
            if text == "yes" {
                assert!(
                    outcome.inventory_changed,
                    "disposition={:?}",
                    outcome.disposition
                );
            }
        }
        let paid:(String,i64)=sqlx::query_as("SELECT blessing_key,fee_gold_units FROM game_character_npc_purchase_receipts WHERE cause_kind=3").fetch_one(&h.pool).await?;
        assert_eq!(
            paid,
            ("oteryn:blessing.the_wisdom_of_solitude".into(), 20_000)
        );
        let bank: i64 = sqlx::query_scalar(
            "SELECT bank_debit_gold_units FROM game_item_fee_burns WHERE cause_kind=3",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(bank, 20_000);
        tokio::time::sleep(std::time::Duration::from_millis(1050)).await;
        for (command_id, text) in [(8, "solitude"), (9, "yes")] {
            let outcome = owner
                .npc_talk(
                    dependencies.actor,
                    UseCommand {
                        game_session_id: session,
                        command_id,
                        item_fence: Some(fence),
                    },
                    NpcTalkIntent {
                        npc_actor: npc,
                        text: text.into(),
                    },
                )
                .await;
            if text == "solitude" {
                assert_eq!(
                    outcome
                        .conversation
                        .map(|reply| reply.lines)
                        .unwrap_or_default(),
                    [WISDOM_OFFER],
                    "Eremo's offer for {text}"
                );
            }
            assert!(!outcome.inventory_changed);
        }
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_character_npc_purchase_receipts")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(count, 2);
        let cell = dependencies
            .runtime
            .lock()
            .await
            .read_actor_position(dependencies.actor)
            .map_err(debug)?
            .position();
        let death = crate::gameplay_transport::actor_spell::PlayerDeath {
            public_cause: None,
            occurrence: crate::durability::character_death::PlayerDeathOccurrence::from_bytes(id(
                220,
            ))
            .map_err(debug)?,
            cell,
        };
        let (settled, _) = owner.commit_death(session, &progression, death).await;
        assert_eq!(settled, crate::gameplay_transport::DeathCommit::Settled);
        let (held,lost):(Vec<String>,i64)=sqlx::query_as("SELECT blessings_before,experience_lost FROM game_character_death_receipts WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(held, vec!["oteryn:blessing.the_wisdom_of_solitude"]);
        assert_eq!(
            u128::try_from(lost)?,
            crate::domain::death::death_experience_loss(120, 1, true).map_err(debug)?
        );
        let held_count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_blessings")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(held_count, 0);

        // The after-delivery promotion purchase gate fails closed even for an existing buyer.
        consumer.release(id(40));
        // Historical death replay uses its committed held set after consumption and Premium lapse.
        let (replayed, _) = owner.commit_death(session, &progression, death).await;
        assert_eq!(replayed, crate::gameplay_transport::DeathCommit::Settled);
        tokio::time::sleep(std::time::Duration::from_millis(1050)).await;
        for (command_id, text) in [(10, "promotion"), (11, "yes")] {
            let outcome = owner
                .npc_talk(
                    dependencies.actor,
                    UseCommand {
                        game_session_id: session,
                        command_id,
                        item_fence: Some(fence),
                    },
                    NpcTalkIntent {
                        npc_actor: npc,
                        text: text.into(),
                    },
                )
                .await;
            assert!(!outcome.unknown);
            assert!(!outcome.inventory_changed);
            if command_id == 11 {
                assert_eq!(
                    outcome.conversation.ok_or("Premium refusal reply")?.lines,
                    ["You need current Premium for this service."]
                );
            }
        }
        assert_eq!(
            owner
                .states
                .premium_sessions
                .lock()
                .map_err(debug)?
                .1
                .get(&session),
            Some(&true)
        );

        // A fresh death after lapse must ignore the still-promoted login display.
        let lapsed_death = crate::gameplay_transport::actor_spell::PlayerDeath {
            public_cause: None,
            occurrence: crate::durability::character_death::PlayerDeathOccurrence::from_bytes(id(
                221,
            ))
            .map_err(debug)?,
            cell,
        };
        // Hold the death's transaction lock while Premium is still current, then revoke
        // only after the writer is demonstrably waiting. A pre-transaction snapshot would
        // incorrectly retain the reduction when this lock is released.
        consumer.prove_for_test(proof);
        let mut blocker = h.pool.begin().await?;
        let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *blocker)
            .await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:character-death:' || encode($1,'hex'),0))")
            .bind(id(221).as_slice())
            .execute(&mut *blocker)
            .await?;
        let monitor_pool = h.pool.clone();
        let revoke_consumer = consumer.clone();
        let revoke_when_blocked = tokio::spawn(async move {
            tokio::time::timeout(std::time::Duration::from_secs(10), async {
                loop {
                    let waiting: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE $1=ANY(pg_blocking_pids(pid)))",
                    )
                    .bind(blocker_pid)
                    .fetch_one(&monitor_pool)
                    .await?;
                    if waiting {
                        break Ok::<(), sqlx::Error>(());
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            })
            .await??;
            revoke_consumer.release(id(40));
            blocker.rollback().await?;
            Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
        });
        let (settled, _) = owner
            .commit_death(session, &progression, lapsed_death)
            .await;
        revoke_when_blocked.await?.map_err(debug)?;
        assert_eq!(settled, crate::gameplay_transport::DeathCommit::Settled);
        let (level, lost, held): (i64, i64, Vec<String>) = sqlx::query_as(
            "SELECT level_before,experience_lost,blessings_before FROM game_character_death_receipts WHERE death_occurrence_id=encode($1,'hex')::uuid",
        )
        .bind(id(221).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert!(held.is_empty());
        assert_eq!(
            u128::try_from(lost)?,
            crate::domain::death::death_experience_loss(u32::try_from(level)?, 0, false)
                .map_err(debug)?
        );
        assert!(
            owner
                .root
                .read_promotion_for_session(&authority, &h.node, fence)
                .await
                .map_err(debug)?
        );

        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn publish_promotion_capacity(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    dependencies: &Dependencies,
    npc: EntityRef,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
) -> TestResult {
    use super::capacity_publication;
    use crate::durability::item_transfer::ItemWeightLookup;
    use crate::gameplay_transport::connection::{FirstEntryOutcome, IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::npc_service as wire;
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, decode_command_result,
        decode_wire_envelope, encode_client_command,
    };
    use std::time::Duration;

    let selected = capacity_publication::select(wire::CAPABILITY_NPC_SERVICE_V1)?;
    let mut admitted = dependencies.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    admitted.continuity.selected_capabilities = selected;
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native items")?;
    let weight = NativeItemWeights(native)
        .weight_of(&super::atelier_fixtures::fixture::fragment_definition(
            "oteryn:item.tibia.i3043",
        ))
        .map_err(debug)?;
    assert!(weight > 0, "the promotion fee has carried weight");

    let (mut server, mut client) = tokio::io::duplex(256 * 1024);
    let serving = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
    let driving = async move {
        let before = loop {
            let frame =
                tokio::time::timeout(Duration::from_secs(2), read_frame(&mut client)).await??;
            if let Some(value) =
                capacity_publication::capacity(decode_wire_envelope(&frame)?, selected)?
            {
                break value;
            }
        };
        let mut reply_sequence = 0;
        for (command_id, text) in [(1, "hi"), (2, "promotion"), (3, "yes")] {
            let payload = wire::encode_npc_talk_intent(&NpcTalkIntent {
                npc_actor: npc,
                text: text.into(),
            })
            .map_err(debug)?;
            let frame = encode_client_command(
                admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id,
                    command_type: wire::COMMAND_TYPE_NPC_TALK_INTENT,
                    payload: &payload,
                },
            )?;
            write_frame(&mut client, &frame).await?;
            loop {
                let frame =
                    tokio::time::timeout(Duration::from_secs(2), read_frame(&mut client)).await??;
                let envelope = decode_wire_envelope(&frame)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload())?;
                    assert_eq!(
                        (result.command_id, result.status),
                        (command_id, CommandStatus::Accepted)
                    );
                    assert_eq!(
                        wire::decode_npc_intent_result(result.payload).map_err(debug)?,
                        NpcIntentDisposition::Ok
                    );
                    reply_sequence = envelope.server_sequence();
                    break;
                }
            }
        }
        let frame = tokio::time::timeout(Duration::from_secs(2), read_frame(&mut client)).await??;
        let envelope = decode_wire_envelope(&frame)?;
        assert_eq!(envelope.server_sequence(), reply_sequence + 1);
        let after = capacity_publication::capacity(envelope, selected)?
            .ok_or("first frame after promotion reply must publish capacity")?;
        assert_eq!(after.capacity, before.capacity);
        assert_eq!(after.free, before.free + 2 * weight);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (_, result) = tokio::join!(serving, driving);
    result
}

async fn atelier_query(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult<oteryn_protocol_oteryn::atelier::v2::AtelierReply> {
    use crate::gameplay_transport::atelier::AtelierWireReply;
    use oteryn_protocol_oteryn::atelier::v2 as wire;

    match owner
        .atelier_command(
            admitted,
            wire::COMMAND_TYPE_ATELIER_V2_QUERY,
            &wire::encode_query(),
        )
        .await
    {
        AtelierWireReply::Payload(bytes) | AtelierWireReply::RefusedPayload(bytes, _) => {
            wire::decode_reply(&bytes).map_err(debug)
        }
        other => Err(format!("Atelier v2 query: {other:?}").into()),
    }
}
