use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::item_mint::*;
use crate::foundation::{CommandId, CommandRef, CommandStatus, MovementLocalPosition};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority,
};
use oteryn_protocol_oteryn::quick_loot::*;
use std::time::Duration;

fn request(action: QuickLootAction) -> QuickLootRequest {
    QuickLootRequest {
        action,
        corpse: None,
        category: None,
        recipient: None,
        recipient_id: None,
        fallback_to_main: false,
        filter_mode: None,
        filter_definition_ref: None,
    }
}

const GOLD: &str = "oteryn:item.tibia.i3031";
const QUIVER: &str = "oteryn:item.tibia.i35562";
const FOOD: &str = "oteryn:item.tibia.i3577";
const PLATINUM: &str = "oteryn:item.tibia.i3035";
const BAG: &str = "oteryn:item.tibia.i2854";

type Reply = (CommandStatus, Vec<u8>);
struct Scenario<'case, 'a, 'b, 'c> {
    owner: &'case ComposedFreshAdmission<'a, 'b, 'c>,
    admitted: AdmittedSession,
    pool: &'case sqlx::PgPool,
    items: Vec<[u8; 16]>,
    corpse: [u8; 16],
    food_ref: u32,
}

fn run_case(
    name: &'static str,
    loot: &'static [(&'static str, u32)],
    resume: bool,
    case: impl for<'case, 'a, 'b, 'c> AsyncFnOnce(Scenario<'case, 'a, 'b, 'c>) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    run_case_then(name, loot, resume, false, case)
}

/// `restart` replaces the Channel owner once the case is done and loots through its successor.
fn run_case_then(
    name: &'static str,
    loot: &'static [(&'static str, u32)],
    resume: bool,
    restart: bool,
    case: impl for<'case, 'a, 'b, 'c> AsyncFnOnce(Scenario<'case, 'a, 'b, 'c>) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async |admin| {
            let harness = Harness::create_with_admission_seed(admin, "f_i07", true, false).await?;
            let recovery = if resume {
                Some(super::house_transfer_fixtures::RecoverySource::start(&harness).await?)
            } else {
                None
            };
            prepare_current_session(&harness).await?;
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
            let (controller, pin) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world,
                    "content-1",
                )?;
            let generation = controller.active().ok_or("active")?;
            let room = pin.qualified_room().clone();
            let frame_digest = pin.frame_binding().digest();
            let deps = Dependencies::with_content(
                pin.into_channel_pin(),
                room,
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            deps.runtime
                .lock()
                .await
                .initialize_pinned_test_position(
                    deps.actor,
                    MovementLocalPosition {
                        x: 7,
                        y: 0,
                        floor: 7,
                    },
                )
                .map_err(debug)?;
            let (consumer, clock, activation, _) =
                crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(
                    id(40),
                );
            harness
                .root
                .latch_premium_activation(
                    &activation.activation_id,
                    activation.switch_over_us,
                    activation.switch_over_us + 60_000_000,
                )
                .await
                .map_err(debug)?;
            let premium =
                crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                    consumer,
                    Some(clock),
                    Some(activation),
                    Some(harness.root.clone()),
                );
            let mut owner = deps.owner(&harness, &authority);
            if let Some(recovery) = &recovery {
                owner.evidence = &recovery.evidence;
            }
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), deps.admitted.game_session_id);
            owner.active_generation = Some(generation);
            deps.initialize(&owner).await;
            let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                harness.root.clone(),
            )
            .current_session_at(deps.admitted.game_session_id)
            .await?
            .0;
            deps.runtime
                .lock()
                .await
                .bind_attacker_lease(
                    deps.actor,
                    current.current_game_session_id(),
                    current.current_character_lease(),
                )
                .map_err(debug)?;
            let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
            sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
            sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice()).bind(generation.identity().client_artifact_digest().as_slice()).bind(frame_digest.as_slice()).execute(&harness.pool).await?;

            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            for seed in [70, 71, 72, 73] {
                sqlx::raw_sql(sqlx::AssertSqlSafe(
                    crate::durability::item_fee_burn::test_support::item(
                        seed,
                        if seed == 73 {
                            "oteryn:item.tibia.i23721"
                        } else {
                            BAG
                        },
                        "definition-r1",
                        1,
                    ),
                ))
                .execute(&mut *tx)
                .await?;
            }
            sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($2,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
            for seed in [71, 72] {
                sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,encode($3,'hex')::uuid)")
                .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(i64::from(seed - 70)).execute(&mut *tx).await?;
            }
            sqlx::query("INSERT INTO game_item_character_inbox_locations(character_id,item_instance_id,world_id,ordinal) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1)")
                .bind(id(41).as_slice()).bind(id(73).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
            let typed = |key: &str| TypedDefinitionRef {
                family: "Item".into(),
                production_key: key.into(),
                revision_ref: "definition-r1".into(),
            };
            let corpse_key = "oteryn:item.tibia.i5973";
            let cause = |purpose: &str, ordinal: u32| {
                // A killed creature's corpse names itself as its source; only such a corpse
                // belongs to the next Channel owner too (`game_ordinary_corpse_drag_source`).
                let source = if restart && purpose == CORPSE_MATERIALIZATION_PURPOSE_KEY {
                    typed(corpse_key)
                } else {
                    TypedDefinitionRef {
                        family: "LootTable".into(),
                        production_key: "fixture:loot.quick".into(),
                        revision_ref: "definition-r1".into(),
                    }
                };
                ItemMintCause::for_test(
                    world,
                    deps.admitted.channel_id,
                    fence.scope_ownership_generation,
                    99,
                    1,
                    source,
                    purpose.into(),
                    ordinal,
                )
            };
            let mut corpse = harness
                .root
                .freeze_item_mint(
                    &authority,
                    &harness.node,
                    ItemMintRequest {
                        cause: cause(CORPSE_MATERIALIZATION_PURPOSE_KEY, 0),
                        item: typed(corpse_key),
                        quantity: 1,
                        ground: GroundPlacement {
                            spatial_position:
                                crate::durability::map_item_mint_audit::map_item_spatial_position(
                                    7, 0, 7,
                                ),
                            corpse_ref: id(99).to_vec(),
                            map_revision: "map-1".into(),
                            content_revision: "content-1".into(),
                            native_room_placement_context: id(6).to_vec(),
                        },
                        content_revision: "content-1".into(),
                        ruleset_revision: "ruleset-1".into(),
                        sim_revision: "sim-1".into(),
                    },
                )
                .await
                .map_err(debug)?;
            let permit = owner.optional_spell_lane_permit().await.ok_or("permit")?;
            let corpse_id = match harness
                .root
                .commit_corpse_mint(&permit, &authority, &harness.node, &mut corpse, id(41))
                .await
                .map_err(debug)?
            {
                ItemMintOutcome::Committed(value) => value.item_instance_id,
                other => return Err(debug(other)),
            };
            let mut items = Vec::new();
            for (index, (key, quantity)) in loot.iter().copied().enumerate() {
                let ordinal = u32::try_from(index + 1)?;
                let mut entry = harness
                    .root
                    .freeze_corpse_loot_mint(
                        &authority,
                        &harness.node,
                        CorpseLootMintRequest {
                            cause: cause("fixture:purpose.quick", ordinal),
                            item: typed(key),
                            quantity,
                            placement: CorpseContainerPlacement {
                                corpse_item_instance_id: corpse_id,
                                placement_ordinal: ordinal,
                                fluid_subtype: None,
                            },
                            content_revision: "content-1".into(),
                            ruleset_revision: "ruleset-1".into(),
                            sim_revision: "sim-1".into(),
                        },
                    )
                    .await
                    .map_err(debug)?;
                match harness
                    .root
                    .commit_corpse_loot_mint(&permit, &authority, &harness.node, &mut entry)
                    .await
                    .map_err(debug)?
                {
                    ItemMintOutcome::Committed(value) => items.push(value.item_instance_id),
                    other => return Err(debug(other)),
                }
            }

            drop(permit);
            let mut admitted = deps.admitted;
            admitted.item_fence = Some(fence);
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 98, 607])
                    .ok_or("quick loot capabilities")?;
            let food_ref = generation
                .native_gameplay()
                .and_then(|n| n.item_index())
                .and_then(|i| i.definition_ref("Item", FOOD, "definition-r1"))
                .ok_or("food definition")?
                .get();
            let session = admitted.game_session_id;
            case(Scenario {
                owner: &owner,
                admitted,
                pool: &harness.pool,
                items: items.clone(),
                corpse: corpse_id,
                food_ref,
            })
            .await?;
            if restart {
                Box::pin(successor_keeps_each_drop_once(
                    &mut owner, &harness, session, corpse_id, &items,
                ))
                .await?;
            }
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            eprintln!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

fn wire(request: QuickLootRequest) -> TestResult<(u32, Vec<u8>)> {
    Ok((
        request.action.command_type(),
        encode_quick_loot_request(&request).map_err(debug)?,
    ))
}

fn assign(category: Option<QuickLootCategory>, bag: u8, fallback: bool) -> QuickLootRequest {
    QuickLootRequest {
        category,
        recipient: Some(QuickLootRecipient::Container),
        recipient_id: Some(id(bag)),
        fallback_to_main: fallback,
        ..request(QuickLootAction::AssignLoot)
    }
}

impl Scenario<'_, '_, '_, '_> {
    async fn send(&mut self, command: (u32, Vec<u8>)) -> TestResult<Reply> {
        let (mut replies, _) = super::parameter_spell_fixtures::exchange(
            self.owner,
            &mut self.admitted,
            &[command],
            false,
            false,
        )
        .await?;
        assert_eq!(replies.len(), 1);
        Ok(replies.remove(0))
    }

    async fn accept(&mut self, request: QuickLootRequest) -> TestResult<Vec<u8>> {
        let (status, payload) = self.send(wire(request)?).await?;
        assert_eq!(status, CommandStatus::Accepted, "{:?}", request.action);
        Ok(payload)
    }

    async fn destinations(&mut self) -> TestResult<QuickLootDestinations> {
        let bytes = self
            .accept(request(QuickLootAction::ReviewDestinations))
            .await?;
        decode_quick_loot_destinations(&bytes).map_err(debug)
    }

    async fn parent(&self, item: [u8; 16]) -> TestResult<(Vec<u8>, i64)> {
        Ok(sqlx::query_as(
            "SELECT uuid_send(parent_item_instance_id), quantity::bigint FROM (
                 SELECT item_instance_id, parent_item_instance_id FROM game_item_nested_entries
                 UNION ALL
                 SELECT item_instance_id, parent_item_instance_id FROM game_item_container_entries
                 UNION ALL
                 SELECT item_instance_id, parent_item_instance_id FROM game_item_corpse_container_entries
             ) e JOIN game_item_instances i USING(item_instance_id)
             WHERE item_instance_id=encode($1,'hex')::uuid AND i.lifecycle=1",
        )
        .bind(item.as_slice())
        .fetch_one(self.pool)
        .await?)
    }

    async fn revoke_carried_recipient(&self, bag: u8) -> TestResult {
        // Move the empty bag into the corpse so the instance stays live but is no longer carried.
        let mut tx = self.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let moved = sqlx::query(
            "WITH removed AS (
                 DELETE FROM game_item_container_entries
                 WHERE item_instance_id=encode($1,'hex')::uuid
                 RETURNING item_instance_id, world_id, placed_transaction_id
             )
             INSERT INTO game_item_corpse_container_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
             SELECT item_instance_id,world_id,encode($2,'hex')::uuid,20,placed_transaction_id FROM removed",
        ).bind(id(bag).as_slice()).bind(self.corpse.as_slice()).execute(&mut *tx).await?;
        assert_eq!(moved.rows_affected(), 1);
        tx.commit().await?;
        Ok(())
    }
}

async fn assert_assignment_rejected(
    mut scenario: Scenario<'_, '_, '_, '_>,
    command: (u32, Vec<u8>),
) -> TestResult {
    scenario.accept(assign(None, 71, true)).await?;
    let before = scenario.destinations().await?;
    assert_eq!(
        before.loot,
        [QuickLootDestination {
            category: None,
            recipient: QuickLootRecipient::Container,
            recipient_id: Some(id(71)),
        }]
    );
    assert!(before.fallback_to_main);
    assert_eq!(
        scenario.send(command).await?,
        (
            CommandStatus::Rejected,
            // Every Quick Loot refusal names its reason; an unresolved assignment is Stale.
            encode_quick_loot_refusal(QuickLootRefusal::Stale)
        )
    );
    assert_eq!(scenario.destinations().await?, before);
    assert_eq!(scenario.parent(id(71)).await?, (id(70).to_vec(), 1));
    assert_eq!(scenario.parent(id(72)).await?, (id(70).to_vec(), 1));
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_quick_loot_receipts")
        .fetch_one(scenario.pool)
        .await?;
    // The accepted assignment and both destination reviews record a receipt; the refused
    // command records none.
    assert_eq!(receipts, 3);
    Ok(())
}

#[test]
fn malformed_managed_assignment_is_rejected_without_replacing_the_destination() -> TestResult {
    run_case(
        "malformed_managed_assignment_is_rejected_without_replacing_the_destination",
        &[],
        false,
        async |scenario| {
            let (kind, mut malformed) = wire(assign(None, 72, false))?;
            // Remove field 5 (recipient UUID) while leaving recipient type Container.
            malformed.truncate(malformed.len() - 18);
            assert_assignment_rejected(scenario, (kind, malformed)).await
        },
    )
}

#[test]
fn stale_managed_destination_is_rejected_without_replacing_the_destination() -> TestResult {
    run_case(
        "stale_managed_destination_is_rejected_without_replacing_the_destination",
        &[],
        false,
        async |scenario| {
            assert_assignment_rejected(scenario, wire(assign(None, 123, false))?).await
        },
    )
}

#[test]
fn quick_loot_uses_main_fallback_when_the_assigned_bag_leaves_character_custody() -> TestResult {
    run_case(
        "quick_loot_uses_main_fallback_when_the_assigned_bag_leaves_character_custody",
        &[(GOLD, 37)],
        false,
        async |mut scenario| {
            scenario.accept(assign(None, 71, true)).await?;
            scenario.revoke_carried_recipient(71).await?;
            let item = scenario.items[0];
            assert_eq!(scenario.parent(item).await?, (scenario.corpse.to_vec(), 37));
            // Select the coin only, leaving the now-unowned bag in the corpse.
            let bytes = scenario
                .accept(QuickLootRequest {
                    corpse: Some(item),
                    ..request(QuickLootAction::Click)
                })
                .await?;
            assert_eq!(
                decode_quick_loot_result(&bytes).map_err(debug)?.items,
                [QuickLootItemResult {
                    item,
                    accepted: true
                }]
            );
            assert_eq!(scenario.parent(item).await?, (id(70).to_vec(), 37));
            assert_eq!(
                scenario.parent(id(71)).await?,
                (scenario.corpse.to_vec(), 1)
            );
            Ok(())
        },
    )
}

#[test]
fn quick_loot_prioritizes_quiver_and_gold_categories_and_preserves_filtered_order() -> TestResult {
    run_case(
        "quick_loot_prioritizes_quiver_and_gold_categories_and_preserves_filtered_order",
        &[
            (FOOD, 1),
            (QUIVER, 1),
            (FOOD, 1),
            (GOLD, 23),
            (PLATINUM, 4),
            (BAG, 1),
        ],
        false,
        async |mut scenario| {
            use QuickLootCategory::{Gold, Quiver};
            // Crystal 201189f8 src/game/game.cpp:3200-3240 filters in corpse order,
            // :3361-3377 falls back to the main backpack, and :3545-3557 classifies gold.
            // https://www.tibiawiki.com.br/wiki/Quick_Looting describes category assignments.
            scenario
                .accept(QuickLootRequest {
                    recipient: Some(QuickLootRecipient::GoldPouch),
                    ..assign(None, 73, true)
                })
                .await?;
            scenario.accept(assign(Some(Quiver), 71, true)).await?;
            scenario.accept(assign(Some(Gold), 72, true)).await?;
            scenario
                .accept(QuickLootRequest {
                    filter_mode: Some(QuickLootFilterMode::Skip),
                    filter_definition_ref: Some(scenario.food_ref),
                    ..request(QuickLootAction::FilterAdd)
                })
                .await?;
            let bytes = scenario.accept(request(QuickLootAction::LootAll)).await?;
            let expected = scenario
                .items
                .iter()
                .copied()
                .zip([false, true, false, true, true, true])
                .map(|(item, accepted)| QuickLootItemResult { item, accepted })
                .collect::<Vec<_>>();
            assert_eq!(
                decode_quick_loot_result(&bytes).map_err(debug)?.items,
                expected
            );
            let placements = [
                (scenario.corpse, 1),
                (id(71), 1),
                (scenario.corpse, 1),
                (id(72), 23),
                (id(72), 4),
                (id(70), 1),
            ];
            for (item, (parent, quantity)) in scenario.items.iter().zip(placements) {
                assert_eq!(scenario.parent(*item).await?, (parent.to_vec(), quantity));
            }
            Ok(())
        },
    )
}

#[test]
fn interrupted_filter_clear_preserves_the_prior_mode_and_list_across_reconnect() -> TestResult {
    run_case(
        "interrupted_filter_clear_preserves_the_prior_mode_and_list_across_reconnect",
        &[],
        true,
        async |mut scenario| {
            scenario
                .accept(QuickLootRequest {
                    filter_mode: Some(QuickLootFilterMode::Accept),
                    filter_definition_ref: Some(scenario.food_ref),
                    ..request(QuickLootAction::FilterAdd)
                })
                .await?;
            scenario
                .accept(QuickLootRequest {
                    filter_mode: Some(QuickLootFilterMode::Skip),
                    ..request(QuickLootAction::FilterSelect)
                })
                .await?;
            let pool = scenario.pool;
            let snapshot = || {
                sqlx::query_as::<_, (bool, Vec<String>, i64)>(
                    "SELECT accept_only,
                   ARRAY(SELECT item_production_key FROM game_character_quick_loot_filters
                         WHERE accepted ORDER BY item_production_key),
                   (SELECT count(*) FROM game_quick_loot_receipts)
                 FROM game_character_quick_loot_settings",
                )
                .fetch_one(pool)
            };
            assert_eq!(snapshot().await?, (false, vec![FOOD.into()], 2));

            let clear = wire(QuickLootRequest {
                filter_mode: Some(QuickLootFilterMode::Accept),
                ..request(QuickLootAction::FilterClear)
            })?;
            let original = scenario.admitted;
            let interrupted_id = original.continuity.next_command_id;
            let lost = disconnect_at_filter_receipt(&scenario, &clear).await?;
            assert_eq!(snapshot().await?, (false, vec![FOOD.into()], 2));
            scenario.owner.root.await_ready().await?;
            assert_eq!(
                scenario
                    .owner
                    .lose_control_for_cause(lost, Duration::ZERO, None)
                    .await,
                crate::gameplay_transport::connection::ControlLossResult::Recorded
            );
            let reference = CommandRef::new(
                lost.game_session_id,
                CommandId::new(interrupted_id).map_err(debug)?,
            );
            let (resumed, replay) = super::item_mutation_receipt::resume_replay_command(
                scenario.owner,
                lost,
                reference,
                clear.0,
                &clear.1,
                original.continuity.server_sequence,
            )
            .await?;
            assert!(replay.is_empty());
            assert_eq!(snapshot().await?, (false, vec![FOOD.into()], 2));
            assert_eq!(
                resumed.continuity.connection_generation,
                original.continuity.connection_generation + 1
            );
            scenario.admitted = resumed;

            let retry_id = resumed.continuity.next_command_id;
            let reply = scenario.send(clear.clone()).await?;
            assert_eq!(reply, (CommandStatus::Accepted, Vec::new()));
            assert_eq!(snapshot().await?, (true, Vec::new(), 3));

            let (replay, _) = super::parameter_spell_fixtures::exchange_from(
                scenario.owner,
                &mut scenario.admitted,
                &[clear],
                false,
                false,
                retry_id,
            )
            .await?;
            assert_eq!(replay, [(CommandStatus::DuplicateReplay, Vec::new())]);
            assert_eq!(snapshot().await?, (true, Vec::new(), 3));
            Ok(())
        },
    )
}

async fn disconnect_at_filter_receipt(
    scenario: &Scenario<'_, '_, '_, '_>,
    command: &(u32, Vec<u8>),
) -> TestResult<AdmittedSession> {
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::write_frame;
    use oteryn_protocol_oteryn::{ClientCommandValue, encode_client_command};
    use tokio::io::AsyncWriteExt;

    let session = scenario.admitted;
    let mut blocker = scenario.pool.begin().await?;
    sqlx::query("LOCK TABLE game_quick_loot_receipts IN SHARE MODE")
        .execute(&mut *blocker)
        .await?;
    let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *blocker)
        .await?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let frame = encode_client_command(
        session.continuity.connection_generation,
        &ClientCommandValue {
            command_id: session.continuity.next_command_id,
            command_type: command.0,
            payload: &command.1,
        },
    )
    .map_err(debug)?;
    write_frame(&mut client, &frame).await?;
    client.shutdown().await?;
    let serving = async {
        match serve_admitted(&mut server, session, scenario.owner, IDLE_LIVENESS).await {
            ConnectionEnd::AdmittedThenDisconnected(lost) => Ok(lost),
            end => Err(format!("interrupted filter connection ended with {end:?}").into()),
        }
    };
    let cutting = async {
        loop {
            let writer: Option<i32> = sqlx::query_scalar(
                "SELECT pid FROM pg_stat_activity WHERE datname=current_database()
                 AND query LIKE 'INSERT INTO game_quick_loot_receipts%'
                 AND $1=ANY(pg_blocking_pids(pid))",
            )
            .bind(blocker_pid)
            .fetch_optional(scenario.pool)
            .await?;
            if let Some(pid) = writer {
                let terminated: bool = sqlx::query_scalar("SELECT pg_terminate_backend($1, 5000)")
                    .bind(pid)
                    .fetch_one(&mut *blocker)
                    .await?;
                assert!(
                    terminated,
                    "blocked filter writer must terminate before unlocking receipts"
                );
                blocker.rollback().await?;
                return Ok::<(), Box<dyn std::error::Error>>(());
            }
            tokio::task::yield_now().await;
        }
    };
    let (lost, ()) = tokio::time::timeout(Duration::from_secs(20), async {
        tokio::try_join!(serving, cutting)
    })
    .await??;
    Ok(lost)
}

/// Every table that can hold an Item, as `game_item_location_exclusive` lists them.
const ITEM_LOCATIONS: [&str; 11] = [
    "game_item_market_escrow_locations",
    "game_item_ground_locations",
    "game_item_container_slots",
    "game_item_container_entries",
    "game_item_corpse_container_entries",
    "game_item_house_interior_locations",
    "game_character_equipment_slots",
    "game_item_character_inbox_locations",
    "game_item_nested_entries",
    "game_item_character_depot_locations",
    "game_bazaar_item_locations",
];

/// The corpse and each of its drops is one live Item, minted once and held in one place; no
/// other Item of the drops' kinds exists.
async fn assert_each_drop_exists_once(
    pool: &sqlx::PgPool,
    corpse: [u8; 16],
    items: &[[u8; 16]],
) -> TestResult {
    let places = ITEM_LOCATIONS
        .iter()
        .map(|table| format!("(SELECT count(*) FROM {table} l WHERE l.item_instance_id=w.item)"))
        .collect::<Vec<_>>()
        .join("+");
    let query = format!(
        "SELECT (SELECT count(*) FROM game_item_instances i
                 WHERE i.item_instance_id=w.item AND i.lifecycle=1),
                (SELECT count(*) FROM game_item_mint_receipts m
                 WHERE m.item_instance_id=w.item),
                {places}
         FROM (SELECT encode($1,'hex')::uuid AS item) w"
    );
    for item in items.iter().chain([&corpse]) {
        let held: (i64, i64, i64) = sqlx::query_as(sqlx::AssertSqlSafe(query.clone()))
            .bind(item.as_slice())
            .fetch_one(pool)
            .await?;
        assert_eq!(held, (1, 1, 1), "live, minted and held once: {item:?}");
    }
    let quivers: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_instances WHERE definition_production_key=$1",
    )
    .bind(QUIVER)
    .fetch_one(pool)
    .await?;
    assert_eq!(quivers, i64::try_from(items.len())?);
    Ok(())
}

/// Gives the corpse the ground row that a kill on a bundle map writes. The fixture mints it on
/// a room without one, and a Channel without a bundle map loots only what it dropped itself.
async fn place_on_bundle_map(
    pool: &sqlx::PgPool,
    corpse: [u8; 16],
    bundle: &crate::map::boot::BundleWorld,
    server_artifact: [u8; 32],
) -> TestResult {
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let placed = sqlx::query(
        "UPDATE game_item_ground_locations
         SET map_revision=$2, native_room_placement_context=$3,
             content_revision='sha256:'||encode($4,'hex')
         WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(corpse.as_slice())
    .bind(crate::durability::map_item_mint_audit::map_revision_of(
        &bundle.map_revision_digest(),
    ))
    .bind(bundle.frame_binding_digest(world).as_slice())
    .bind(server_artifact.as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(placed.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

/// A restarted Channel owns the same Items: the drop left in the corpse can be looted, the one
/// taken before the restart cannot be taken again.
async fn successor_keeps_each_drop_once(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    session: crate::foundation::GameSessionId,
    corpse: [u8; 16],
    items: &[[u8; 16]],
) -> TestResult {
    use crate::durability::item_loop_move::{QuickLootCommand, QuickLootInput};
    use crate::gameplay_transport::item_ref_admission::NativeItemWeights;

    let [taken, left] = items else {
        return Err("two drops".into());
    };
    let generation = owner.active_generation.ok_or("active content")?;
    let native = generation.native_gameplay().ok_or("native content")?;
    let bundle = super::qn1_elemental_world_pin_fixtures::world(native, false)?;
    place_on_bundle_map(
        &harness.pool,
        corpse,
        &bundle,
        generation.identity().server_artifact_digest(),
    )
    .await?;
    let (_, fence) =
        super::corpse_decay_fixtures::restart_rat_session(owner, harness, session).await?;
    super::journal_inventory::runtime_role(owner.root).await?;
    assert_each_drop_exists_once(&harness.pool, corpse, items).await?;
    let permit = owner.optional_spell_lane_permit().await.ok_or("permit")?;
    for (command_id, item, expected) in [
        (90_000, left, true),
        (90_001, left, false),
        (90_002, taken, false),
    ] {
        let looted = owner
            .root
            .commit_quick_loot(
                &permit,
                owner.character,
                owner.holder,
                fence,
                &NativeItemWeights(native),
                QuickLootCommand {
                    command: CommandRef::new(session, CommandId::new(command_id).map_err(debug)?),
                    cell: crate::durability::map_item_mint_audit::map_item_spatial_position(
                        7, 0, 7,
                    )
                    .try_into()
                    .map_err(|_| "corpse cell")?,
                    loop_map_revision: Some(bundle.map_revision().into()),
                    premium: true,
                    input: QuickLootInput::Legacy(QuickLootRequest {
                        corpse: Some(*item),
                        ..request(QuickLootAction::Click)
                    }),
                    selected_corpse: Some(*item),
                    include_committed_corpse_count: false,
                },
            )
            .await?;
        let accepted = match looted {
            Ok(bytes) => decode_quick_loot_result(&bytes)
                .map_err(debug)?
                .items
                .iter()
                .any(|entry| entry.accepted),
            Err(_) => false,
        };
        assert_eq!(accepted, expected, "{item:?}");
        assert_each_drop_exists_once(&harness.pool, corpse, items).await?;
    }
    Ok(())
}

#[test]
fn a_corpse_drop_exists_once_after_creation_looting_and_a_restart() -> TestResult {
    run_case_then(
        "a_corpse_drop_exists_once_after_creation_looting_and_a_restart",
        // A quiver does not stack, so looting moves this very Item.
        &[(QUIVER, 1), (QUIVER, 1)],
        false,
        true,
        async |mut scenario| {
            let (pool, corpse, items) = (scenario.pool, scenario.corpse, scenario.items.clone());
            let [taken, left] = items[..] else {
                return Err("two drops".into());
            };
            assert_each_drop_exists_once(pool, corpse, &items).await?;
            for item in [taken, left] {
                assert_eq!(scenario.parent(item).await?, (corpse.to_vec(), 1));
            }

            scenario.accept(assign(None, 71, true)).await?;
            let click = wire(QuickLootRequest {
                corpse: Some(taken),
                ..request(QuickLootAction::Click)
            })?;
            let command_id = scenario.admitted.continuity.next_command_id;
            let (status, _) = scenario.send(click.clone()).await?;
            assert_eq!(status, CommandStatus::Accepted);
            assert_ne!(scenario.parent(taken).await?.0, corpse.to_vec());
            assert_eq!(scenario.parent(left).await?, (corpse.to_vec(), 1));
            assert_each_drop_exists_once(pool, corpse, &items).await?;

            // The same command again answers from its receipt and moves nothing.
            let (replay, _) = super::parameter_spell_fixtures::exchange_from(
                scenario.owner,
                &mut scenario.admitted,
                &[click],
                false,
                false,
                command_id,
            )
            .await?;
            assert_eq!(replay.len(), 1);
            assert_eq!(replay[0].0, CommandStatus::DuplicateReplay);
            assert_each_drop_exists_once(pool, corpse, &items).await
        },
    )
}
