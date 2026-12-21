use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority},
};
use oteryn_protocol_oteryn::{CommandStatus, depot_search as wire};

#[derive(Clone, Copy)]
enum Case {
    Malformed,
    Missing,
    Stale,
    Away,
    Unavailable,
    Full,
    LostReply,
    StashReplay,
    StashDeadline,
    Mixed,
    Parity,
    Superseded,
}

#[test]
fn depot_search_rejects_malformed_payload_without_moving_custody() -> TestResult {
    scenario(
        Case::Malformed,
        "depot_search_rejects_malformed_payload_without_moving_custody",
    )
}

#[test]
fn depot_search_reports_missing_definition_without_moving_custody() -> TestResult {
    scenario(
        Case::Missing,
        "depot_search_reports_missing_definition_without_moving_custody",
    )
}

#[test]
fn depot_search_rejects_stale_fence_without_moving_custody() -> TestResult {
    scenario(
        Case::Stale,
        "depot_search_rejects_stale_fence_without_moving_custody",
    )
}

#[test]
fn depot_search_rejects_retrieval_away_from_locker() -> TestResult {
    scenario(
        Case::Away,
        "depot_search_rejects_retrieval_away_from_locker",
    )
}

#[test]
fn depot_search_reports_unavailable_storage_without_moving_custody() -> TestResult {
    scenario(
        Case::Unavailable,
        "depot_search_reports_unavailable_storage_without_moving_custody",
    )
}

#[test]
fn depot_search_reports_no_room_and_preserves_all_instances() -> TestResult {
    scenario(
        Case::Full,
        "depot_search_reports_no_room_and_preserves_all_instances",
    )
}

#[test]
fn depot_search_replays_dropped_batch_reply_without_moving_twice() -> TestResult {
    scenario(
        Case::LostReply,
        "depot_search_replays_dropped_batch_reply_without_moving_twice",
    )
}

#[test]
fn depot_search_stash_replays_after_balance_reaches_zero() -> TestResult {
    scenario(
        Case::StashReplay,
        "depot_search_stash_replays_after_balance_reaches_zero",
    )
}

#[test]
fn depot_search_stash_replays_after_committed_withdrawal_deadline() -> TestResult {
    scenario(
        Case::StashDeadline,
        "depot_search_stash_replays_after_committed_withdrawal_deadline",
    )
}

#[test]
fn depot_search_retrieves_mixed_holdings_as_two_batches() -> TestResult {
    scenario(
        Case::Mixed,
        "depot_search_retrieves_mixed_holdings_as_two_batches",
    )
}

#[test]
fn depot_search_details_by_source_and_tier_then_retrieves_one_or_all() -> TestResult {
    scenario(
        Case::Parity,
        "depot_search_details_by_source_and_tier_then_retrieves_one_or_all",
    )
}

#[test]
fn depot_search_superseded_generation_cannot_move_custody() -> TestResult {
    scenario(
        Case::Superseded,
        "depot_search_superseded_generation_cannot_move_custody",
    )
}

fn scenario(case: Case, name: &'static str) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || exercise(case, name).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "depot search scenario panicked")?
        .map_err(Into::into)
}

fn exercise(case: Case, name: &str) -> TestResult {
    run(async move |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "f_e08", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, activation) =
            super::death_ml_loss_composed::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        deps.room = activation.qualified_room().clone();
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native gameplay")?;
        let index = native.item_index().ok_or("item index")?;
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        // Reuse E2E-WORLD-1's actual bundle fixture, including the locker at x=6.
        let (bytes, mut pins) = crate::map::boot::tests::bundle_with_item_ids(
            (
                "oteryn:item.tibia.i2854",
                reference("oteryn:item.tibia.i2854").ok_or("bag")?.get() - 1,
            ),
            (
                "oteryn:item.tibia.i3031",
                reference("oteryn:item.tibia.i3031").ok_or("gold")?.get() - 1,
            ),
        );
        // E2E-WORLD-1 authors the depot town on the fixture's locker before boot.
        let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
        bundle
            .sectors
            .first_mut()
            .ok_or("bundle sector")?
            .tiles
            .iter_mut()
            .find(|tile| tile.x == 6)
            .ok_or("locker tile")?
            .items
            .get_mut(1)
            .ok_or("locker item")?
            .attrs
            .depot = Some(0);
        let bytes =
            oteryn_world_bundle::writer::write(&bundle.manifest, &bundle.sectors, &bundle.spawns)
                .map_err(debug)?;
        pins.digest = oteryn_world_bundle::bundle::read(&bytes)
            .map_err(debug)?
            .digest;
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let world = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: crate::map::overlay::TilePos {
                    x: 7,
                    y: 0,
                    floor: -7,
                },
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| {
                let policy = native.item_policy(key, "definition-r1")?.record();
                let crate::content::ReferenceItemField::Known(physical) =
                    &policy.semantics.physical
                else {
                    return None;
                };
                Some(crate::map::facts::ItemDefinition {
                    reference: reference(key)?,
                    solid: policy.attributes.blocks_movement,
                    blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                    pickupable: physical.pickupable
                        == crate::content::ReferenceItemField::Known(true),
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            activation.frame_binding().digest(),
            world.map_revision_digest(),
            (7, 0, 7),
        );
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice()).bind(activation.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        // Initialize epoch zero from the same issued generation, before seeding value.
        // The cyclopedia seed uses placeholder digests and cannot precede this activation.
        sqlx::query("SELECT game_world_reset_initialize(encode($1,'hex')::uuid,$2,$3,$4,$5,$6,'TIBIA_SERVER_SAVE_BERLIN_06',1)")
            .bind(id(42).as_slice()).bind(world.base().digest().as_slice())
            .bind("client-e2e-bundle")
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(activation.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            4,
            pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: if matches!(case, Case::Away) { 2 } else { 7 },
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&h.pool).await?;
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::connection::fresh_capability_selection(
                &owner,
                &[4, 6, 37, 62, 153, 751],
            )
            .await
            .ok_or("depot search capability")?;

        assert!(admitted.continuity.selected_capabilities.contains(153));
        let result = check_case(&h, &owner, admitted, case).await;
        drop(owner);
        drop(authority);
        drop(seal);
        let cleanup = h.cleanup().await;
        result?;
        cleanup?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn check_case(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    case: Case,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("depot search actor")?;
    sqlx::query(
        "INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT (id) DO NOTHING",
    )
    .execute(&h.pool)
    .await?;
    seed_depot(h).await?;
    if matches!(
        case,
        Case::Full
            | Case::LostReply
            | Case::StashReplay
            | Case::StashDeadline
            | Case::Mixed
            | Case::Parity
    ) {
        seed_inbox(h, u8::from(matches!(case, Case::Parity))).await?;
    }
    if matches!(case, Case::Full) {
        let bags = (100..120)
            .map(|id| (id, "oteryn:item.tibia.i2854", 1, 0))
            .collect::<Vec<_>>();
        super::item_forge_fixtures::support::seed_items(h, &bags).await?;
        let payload =
            wire::encode_request(wire::Request::Search { client_id: 37109 }).map_err(debug)?;
        let (status, bytes) = super::cyclopedia_fixtures::support::exchange(
            owner,
            &mut admitted,
            1,
            wire::COMMAND_TYPE_DEPOT_SEARCH,
            &payload,
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        let found = wire::decode_reply(&bytes).map_err(debug)?;
        assert_eq!(found.outcome, wire::Outcome::Found);
        assert_eq!(found.results.len(), 1);
        let row = &found.results[0];
        assert_eq!((row.depot, row.stash, row.inbox), (3, 0, 2));
        eprintln!("E08_CAPACITY_SEARCH {bytes:?}");
    }
    if matches!(
        case,
        Case::StashReplay | Case::StashDeadline | Case::Mixed | Case::Parity
    ) {
        seed_stash(h, owner, admitted).await?;
        let found = command(
            owner,
            &mut admitted,
            wire::Request::Search { client_id: 37109 },
        )
        .await?;
        assert_eq!((found.outcome, found.retrieved), (wire::Outcome::Found, 0));
        assert_eq!(found.results.len(), 1);
        let row = &found.results[0];
        assert_eq!((row.depot, row.stash, row.inbox), (3, 4, 2));
    }
    if matches!(
        case,
        Case::LostReply | Case::StashReplay | Case::StashDeadline
    ) {
        lost_reply(h, owner, admitted, case).await?;
        return Ok(());
    }
    if matches!(case, Case::Mixed) {
        return mixed_retrieval(h, owner, &mut admitted).await;
    }
    if matches!(case, Case::Parity) {
        parity(h, owner, &mut admitted).await?;
        return Ok(());
    }
    if matches!(case, Case::Superseded) {
        let changed = sqlx::query(
            "UPDATE game_durability_reconnect_sessions
             SET current_generation=current_generation+1
             WHERE game_session_id=encode($1,'hex')::uuid",
        )
        .bind(admitted.game_session_id.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
        assert_eq!(changed.rows_affected(), 1);
        let successor =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(admitted.game_session_id)
                .await?
                .0;
        let successor_fence =
            crate::gameplay_transport::item_fence_of(successor).ok_or("successor item fence")?;
        assert_ne!(
            Some(successor_fence.connection_generation),
            admitted.item_fence.map(|fence| fence.connection_generation)
        );
    }
    let before = custody(h).await?;
    let inbox = i64::from(matches!(case, Case::Full)) * 2;
    assert_eq!(before, (3, 0, 0, inbox));
    let request = wire::Request::Retrieve {
        client_id: if matches!(case, Case::Missing) {
            1
        } else {
            37109
        },
        all: true,
    };
    let payload = wire::encode_request(request).map_err(debug)?;
    let reply = if matches!(case, Case::Stale | Case::Superseded) {
        let fence = admitted.item_fence.as_mut().ok_or("item fence")?;
        if matches!(case, Case::Stale) {
            fence.character_lease_generation += 1;
        }
        owner
            .depot_search_command(actor, admitted, 1, request)
            .await
    } else {
        if matches!(case, Case::Unavailable) {
            sqlx::query(
                "ALTER TABLE game_character_stash_balances RENAME TO f_e08_unavailable_stash",
            )
            .execute(&h.pool)
            .await?;
        }
        let command_id = admitted.continuity.next_command_id;
        let (status, bytes) = super::cyclopedia_fixtures::support::exchange(
            owner,
            &mut admitted,
            command_id,
            wire::COMMAND_TYPE_DEPOT_SEARCH,
            if matches!(case, Case::Malformed) {
                &[0xff]
            } else {
                &payload
            },
        )
        .await?;
        if matches!(case, Case::Malformed) {
            assert_eq!((status, bytes), (CommandStatus::Rejected, Vec::new()));
            assert_eq!(custody(h).await?, before);
            return Ok(());
        }
        assert_eq!(status, CommandStatus::Accepted);
        if matches!(case, Case::Full) {
            eprintln!("E08_CAPACITY_REFUSAL {bytes:?}");
        }
        wire::decode_reply(&bytes).map_err(debug)?
    };
    assert_eq!(
        reply,
        wire::Reply {
            outcome: if matches!(case, Case::Missing) {
                wire::Outcome::NotFound
            } else if matches!(case, Case::Full) {
                wire::Outcome::NoRoom
            } else {
                wire::Outcome::Rejected
            },
            retrieved: 0,
            results: Vec::new(),
        }
    );
    assert_eq!(custody(h).await?, before);
    Ok(())
}

async fn seed_depot(h: &Harness) -> TestResult {
    super::item_forge_fixtures::support::seed_items(h, &[(90, "oteryn:item.tibia.i37109", 3, 0)])
        .await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(90).as_slice())
    .execute(&mut *tx)
    .await?;
    let bag = crate::durability::item_fee_burn::test_support::item(
        70,
        "oteryn:item.tibia.i2854",
        "definition-r1",
        1,
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(bag))
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_item_container_slots
         (character_id,item_instance_id,world_id,placed_transaction_id)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)",
    )
    .bind(id(41).as_slice())
    .bind(id(70).as_slice())
    .bind(id(42).as_slice())
    .bind(id(74).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_item_character_depot_locations
         (character_id,world_id,item_instance_id,town_id,box_number,ordinal)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,0,1,1)",
    )
    .bind(id(41).as_slice())
    .bind(id(42).as_slice())
    .bind(id(90).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_character_depot_box_counters
                 (character_id,town_id,box_number,next_ordinal,committed)
                 VALUES(encode($1,'hex')::uuid,0,1,2,1)",
    )
    .bind(id(41).as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn custody(h: &Harness) -> TestResult<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT COALESCE(sum(i.quantity),0)::bigint
                 FROM game_item_character_depot_locations JOIN game_item_instances i USING(item_instance_id)),
                (SELECT COALESCE(sum(i.quantity),0)::bigint
                 FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id)
                 WHERE i.definition_production_key='oteryn:item.tibia.i37109' AND i.lifecycle=1),
                (SELECT count(*) FROM game_item_loop_move_receipts),
                (SELECT COALESCE(sum(i.quantity),0)::bigint
                 FROM game_item_character_inbox_locations JOIN game_item_instances i USING(item_instance_id))",
    )
    .fetch_one(&h.pool)
    .await?)
}

async fn stash_quantity(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE(sum(quantity),0)::bigint FROM game_character_stash_balances
         WHERE definition_key='oteryn:item.tibia.i37109'",
    )
    .fetch_one(&h.pool)
    .await?)
}

async fn seed_inbox(h: &Harness, tier: u8) -> TestResult {
    super::item_forge_fixtures::support::seed_items(
        h,
        &[(91, "oteryn:item.tibia.i37109", 2, tier)],
    )
    .await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(91).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_item_character_inbox_locations(character_id,world_id,item_instance_id,ordinal)
                 VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,11)")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(id(91).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn seed_stash(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::{connection::UseCommand, item_view::ItemKey};
    use oteryn_protocol_oteryn::stash::{StashAction, StashIntent, StashOutcome};
    super::item_forge_fixtures::support::seed_items(h, &[(92, "oteryn:item.tibia.i37109", 4, 0)])
        .await?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let result = owner
        .stash(
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: 700,
                item_fence: admitted.item_fence,
            },
            StashIntent {
                page: 0,
                action: StashAction::Stow(oteryn_protocol_oteryn::item_view::ItemHandle::MIN),
            },
            Some(ItemKey::Instance(id(92))),
            true,
        )
        .await
        .ok_or("stash stow result")?;
    assert_eq!(result.outcome, StashOutcome::Committed);
    Ok(())
}

async fn command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    request: wire::Request,
) -> TestResult<wire::Reply> {
    let command_id = admitted.continuity.next_command_id;
    let payload = wire::encode_request(request).map_err(debug)?;
    let (status, bytes) = super::cyclopedia_fixtures::support::exchange(
        owner,
        admitted,
        command_id,
        wire::COMMAND_TYPE_DEPOT_SEARCH,
        &payload,
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    wire::decode_reply(&bytes).map_err(debug)
}

fn empty_reply(outcome: wire::Outcome, retrieved: u32) -> wire::Reply {
    wire::Reply {
        outcome,
        retrieved,
        results: Vec::new(),
    }
}

async fn mixed_retrieval(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    // Crystal 201189f8 src/creatures/players/player.cpp:10132-10179
    // distinguishes Depot and Inbox locations and reports stash separately.
    let detail = command(
        owner,
        admitted,
        wire::Request::Detail {
            client_id: 37109,
            tier: 0,
        },
    )
    .await?;
    assert_eq!(detail.outcome, wire::Outcome::Detailed);
    assert_eq!(detail.results.len(), 1);
    assert_eq!(
        detail.results[0].locations,
        [
            wire::ItemLocation {
                depot_box: Some(wire::DepotBox {
                    town_id: 0,
                    box_number: 1
                }),
                path: vec![1],
                quantity: 3,
            },
            wire::ItemLocation {
                depot_box: None,
                path: vec![11],
                quantity: 2
            },
        ]
    );

    assert_eq!(custody(h).await?, (3, 0, 0, 2));
    assert_eq!(stash_quantity(h).await?, 4);
    let retrieve = wire::Request::Retrieve {
        client_id: 37109,
        all: true,
    };
    assert_eq!(
        command(owner, admitted, retrieve).await?,
        empty_reply(wire::Outcome::Retrieved, 4),
    );
    assert_eq!(custody(h).await?, (3, 4, 0, 2));
    assert_eq!(stash_quantity(h).await?, 0);

    assert_eq!(
        command(owner, admitted, retrieve).await?,
        empty_reply(wire::Outcome::Retrieved, 5),
    );
    assert_eq!(custody(h).await?, (0, 9, 2, 0));
    assert_eq!(stash_quantity(h).await?, 0);
    assert_eq!(
        command(owner, admitted, wire::Request::Search { client_id: 37109 }).await?,
        empty_reply(wire::Outcome::NotFound, 0),
    );
    Ok(())
}

async fn parity(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    // Crystal 201189f8 src/creatures/players/player.cpp:10132-10179 counts
    // stash only at tier zero and distinguishes Depot from Inbox by the source container.
    let base = command(
        owner,
        admitted,
        wire::Request::Detail {
            client_id: 37109,
            tier: 0,
        },
    )
    .await?;
    assert_eq!(base.outcome, wire::Outcome::Detailed);
    assert_eq!(
        base.results,
        [wire::SearchResult {
            client_id: 37109,
            depot: 3,
            stash: 4,
            inbox: 0,
            locations: vec![wire::ItemLocation {
                depot_box: Some(wire::DepotBox {
                    town_id: 0,
                    box_number: 1
                }),
                path: vec![1],
                quantity: 3,
            }],
            locations_truncated: false,
            tiers: vec![wire::TierCount { tier: 0, count: 7 }],
        }]
    );
    let tiered = command(
        owner,
        admitted,
        wire::Request::Detail {
            client_id: 37109,
            tier: 1,
        },
    )
    .await?;
    assert_eq!(tiered.outcome, wire::Outcome::Detailed);
    assert_eq!(
        tiered.results,
        [wire::SearchResult {
            client_id: 37109,
            depot: 0,
            stash: 0,
            inbox: 2,
            locations: vec![wire::ItemLocation {
                depot_box: None,
                path: vec![11],
                quantity: 2,
            }],
            locations_truncated: false,
            tiers: vec![wire::TierCount { tier: 1, count: 2 }],
        }]
    );
    assert_eq!(
        command(
            owner,
            admitted,
            wire::Request::Retrieve {
                client_id: 37109,
                all: false
            }
        )
        .await?,
        empty_reply(wire::Outcome::Retrieved, 1)
    );
    assert_eq!(custody(h).await?, (3, 1, 0, 2));
    assert_eq!(stash_quantity(h).await?, 3);
    assert_eq!(
        command(
            owner,
            admitted,
            wire::Request::Retrieve {
                client_id: 37109,
                all: true
            }
        )
        .await?,
        empty_reply(wire::Outcome::Retrieved, 3)
    );
    assert_eq!(custody(h).await?, (3, 4, 0, 2));
    assert_eq!(stash_quantity(h).await?, 0);
    Ok(())
}

async fn lost_reply(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    case: Case,
) -> TestResult {
    use crate::foundation::{MessageType, decode_wire_envelope};
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::stash::commit_fault::CommitFault;
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::{ClientCommandValue, encode_client_command};
    let stash = matches!(case, Case::StashReplay | Case::StashDeadline);
    let quantity = if stash { 4 } else { 5 };
    let expected_custody = if stash { (3, 4, 0, 2) } else { (0, 5, 2, 0) };
    let deadline = matches!(case, Case::StashDeadline);
    let fault = std::sync::Arc::new(CommitFault::default());
    let payload = wire::encode_request(wire::Request::Retrieve {
        client_id: 37109,
        all: true,
    })
    .map_err(debug)?;
    let command_id = admitted.continuity.next_command_id;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    if deadline {
        fault.arm(command_id);
    }
    let server_task = fault.scope(serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS));
    let client_fault = &fault;
    let session = admitted.game_session_id;
    let payload_ref = payload.as_slice();
    let client_task = async move {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let frame = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id,
                command_type: wire::COMMAND_TYPE_DEPOT_SEARCH,
                payload: payload_ref,
            },
        )
        .map_err(debug)?;
        write_frame(&mut client, &frame).await?;
        let received = async {
            if deadline {
                client_fault.reached().await.map_err(|_| "stash commit fault was not reached")?;
            }
            // Observe durable commit without consuming the command result, then drop the connection.
            loop {
                let receipt = if stash {
                    use oteryn_protocol_oteryn::stash::{StashAction, decode_stash_intent};
                    let intent: Option<Vec<u8>> = sqlx::query_scalar(
                        "SELECT o.intent FROM game_character_stash_operations o
                         JOIN game_character_stash_entries e USING(transaction_id)
                         WHERE o.game_session_id=encode($1,'hex')::uuid AND o.command_id=$2::text::numeric
                           AND o.command_type=$3 AND o.wire_intent=$4
                           AND o.batch_ordinal=0 AND o.container_ordinal=0
                           AND o.created_xact_id=e.created_xact_id AND e.quantity_after=0",
                    )
                    .bind(session.as_bytes().as_slice())
                    .bind(command_id.to_string())
                    .bind(i64::from(wire::COMMAND_TYPE_DEPOT_SEARCH))
                    .bind(payload_ref)
                    .fetch_optional(&h.pool)
                    .await?;
                    if let Some(intent) = intent {
                        let StashAction::Withdraw { amount, .. } =
                            decode_stash_intent(&intent).map_err(debug)?.action
                        else {
                            return Err("depot receipt did not withdraw from stash".into());
                        };
                        Some(i64::from(amount))
                    } else {
                        None
                    }
                } else {
                    sqlx::query_scalar::<_, i64>(
                        "SELECT retrieved FROM game_depot_search_retrieve_receipts
                         WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric",
                    )
                    .bind(session.as_bytes().as_slice())
                    .bind(command_id.to_string())
                    .fetch_optional(&h.pool)
                    .await?
                };
                if let Some(retained) = receipt {
                    assert_eq!(retained, i64::from(quantity));
                    break;
                }
                tokio::task::yield_now().await;
            }
            if deadline {
                super::maintain_ready(owner.root).await?;
            }
            Ok::<(), Box<dyn std::error::Error>>(())
        }.await;
        drop(client);
        if deadline {
            client_fault.release();
        }
        received
    };
    let (ended, client_result) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        super::fixture::join_two(server_task, client_task),
    )
    .await?;
    client_result?;
    let ConnectionEnd::AdmittedThenDisconnected(mut resumed) = ended else {
        return Err(format!("retrieval did not end in disconnect: {ended:?}").into());
    };
    assert_eq!(custody(h).await?, expected_custody);
    let retained = owner
        .replay_or_fence(
            admitted,
            oteryn_protocol_oteryn::ClientCommandView {
                command_id,
                command_type: wire::COMMAND_TYPE_DEPOT_SEARCH,
                payload: &payload,
            },
        )
        .await?;
    let Some(crate::durability::command_replay::CommandReceipt::Payload(retained)) = retained
    else {
        return Err("missing durable batch reply".into());
    };
    assert_eq!(
        wire::decode_reply(&retained).map_err(debug)?,
        empty_reply(wire::Outcome::Retrieved, quantity),
    );
    let (status, bytes) = super::cyclopedia_fixtures::support::exchange(
        owner,
        &mut resumed,
        command_id,
        wire::COMMAND_TYPE_DEPOT_SEARCH,
        &payload,
    )
    .await?;
    assert_eq!(status, CommandStatus::DuplicateReplay);
    assert_eq!(
        wire::decode_reply(&bytes).map_err(debug)?,
        empty_reply(wire::Outcome::Retrieved, quantity)
    );
    assert_eq!(custody(h).await?, expected_custody);
    if stash {
        assert_eq!(stash_quantity(h).await?, 0);
        use crate::durability::command_replay::{CommandReceipt, ReceiptKey};
        use crate::foundation::{CommandId, CommandRef};
        let fence = admitted.item_fence.ok_or("original item fence")?;
        for (client_id, all) in [(37109, false), (3031, true)] {
            let changed =
                wire::encode_request(wire::Request::Retrieve { client_id, all }).map_err(debug)?;
            let receipt = owner
                .root
                .probe_stash_receipt(
                    ReceiptKey {
                        command: CommandRef::new(session, CommandId::new(command_id)?),
                        command_type: wire::COMMAND_TYPE_DEPOT_SEARCH,
                        payload: &changed,
                    },
                    fence,
                )
                .await?;
            assert!(matches!(receipt, Some(CommandReceipt::Stale)));
        }
        let (operations, depot_receipts, loop_children): (i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_character_stash_operations
                       WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric),
                    (SELECT count(*) FROM game_depot_search_retrieve_receipts),
                    (SELECT count(*) FROM game_item_loop_move_receipts WHERE quick_loot_ordinal>0)",
        )
        .bind(session.as_bytes().as_slice()).bind(command_id.to_string())
        .fetch_one(&h.pool).await?;
        assert_eq!((operations, depot_receipts, loop_children), (1, 0, 0));
    }
    Ok(())
}
