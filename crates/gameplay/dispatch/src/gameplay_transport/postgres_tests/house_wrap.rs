//! HOUSE-ITEM-WIRE-1: framed commands, real composed House owner and runtime-role PG.
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use super::house_wrap_fixtures::{wrap_bundle};

use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{
    RecoverySource, prepare_owned_session, assert_on_house_entry_threshold,
};
use super::{Dependencies, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::house_scope_handoff::{
    HouseId, HouseScopeAssignmentCommand, HouseScopeAssignmentRequest,
};
use crate::durability::runtime_scope_assignment::{ControlActor, OperationKey};
use crate::foundation::{
    ChannelContentPin, CharacterId, CharacterLease, MessageType, MovementLocalPosition,
    decode_wire_envelope,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
    house_wrap as wire,
};

const HOUSE: &str = "oteryn:content.house.admiral_s_avenue_1";
const POSITION: [i32; 3] = [32310, 32804, 7];

#[derive(Clone, Copy)]
enum WrapFault {
    None,
    CommitRollback,
    StatementRefusedOnce,
    StatementFails,
    CommitAckLost,
    CommittedBeforeAclEdit,
    PreflightRead,
    ContendedReceipt,
    DispenserLostAck,
}

#[test]
fn house_wrap_dispatch_postgres_roundtrip_replay_and_refusal() -> TestResult {
    run_wrap_case(false, false, WrapFault::None)
}

#[test]
fn cach1_snowman_counts_each_fresh_unwrap() -> TestResult {
    run_wrap_case(true, false, WrapFault::None)
}

#[test]
fn house_wrap_catalogue_matches_clicked_handle_postgres() -> TestResult {
    run_wrap_case(false, true, WrapFault::None)
}

#[test]
fn house_wrap_commit_rollback_returns_refusal_and_allows_next_wrap() -> TestResult {
    run_wrap_case(false, false, WrapFault::CommitRollback)
}

#[test]
fn house_wrap_repeats_a_statement_another_lock_refused_postgres() -> TestResult {
    run_wrap_case(false, false, WrapFault::StatementRefusedOnce)
}

#[test]
fn house_wrap_failed_statement_returns_refusal_and_keeps_the_session_postgres() -> TestResult {
    run_wrap_case(false, false, WrapFault::StatementFails)
}

#[test]
fn house_wrap_unreadable_kit_target_sequences_refusal_postgres() -> TestResult {
    run_wrap_case(false, false, WrapFault::PreflightRead)
}

#[test]
fn house_wrap_lost_ack_and_unreadable_receipt_settles_on_resume_postgres() -> TestResult {
    run_wrap_case(false, false, WrapFault::CommitAckLost)
}

#[test]
fn house_wrap_committed_before_acl_edit_replays_on_resume_postgres() -> TestResult {
    run_wrap_case(false, false, WrapFault::CommittedBeforeAclEdit)
}

#[test]
fn house_wrap_receipt_waits_for_brief_admission_lock_and_keeps_socket_postgres() -> TestResult {
    run_wrap_case(false, false, WrapFault::ContendedReceipt)
}

fn run_wrap_case(snowman: bool, handles: bool, fault: WrapFault) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            run(async |admin| {
                let started = std::time::Instant::now();
                let h =
                    Harness::create_with_admission_seed(admin, "house_wrap", true, false).await?;
                let result = scenario(&h, false, snowman, false, handles, fault).await;
                h.cleanup().await?;
                result?;
                println!(
                    "PG_MARKER house-wrap roundtrip replay refusals elapsed={:?}",
                    started.elapsed()
                );
                Ok(())
            })
            .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "house wrap thread panicked")??;
    Ok(())
}

#[test]
fn srx1_house_cask_charge_checkpoint_exhaustion_and_replay_postgres()->TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none(){return Ok(());}
    std::thread::Builder::new().stack_size(256<<20).spawn(||{
        run(async |admin|{
            let started=std::time::Instant::now();
            let h=Harness::create_with_admission_seed(admin,"srx1_house_cask",true,false).await?;
            let result=scenario(&h,true,false,false,false,WrapFault::None).await;
            h.cleanup().await?;result?;
            eprintln!("SRX1_PG House cask checkpoint/exhaustion/replay elapsed={:?}",started.elapsed());
            Ok(())
        }).map_err(|error|error.to_string())
    })?.join().map_err(|_|"House cask PG thread panicked")??;
    Ok(())
}

pub(super) fn dispenser_lost_ack_scenario() -> TestResult {
    run(async |admin| {
        let h=Harness::create_with_admission_seed(admin,"dispenser_lost_ack",true,false).await?;
        let result=scenario(&h,true,false,false,false,WrapFault::DispenserLostAck).await;
        h.cleanup().await?;
        result
    })
}

#[test]
fn house_store_refuses_ordinary_items_before_platform_debit() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("house-store-capacity", || {
        run(async |admin| {
            let harness = Harness::create_with_admission_seed(admin, "house_store", true, false).await?;
            let result = scenario(&harness, false, false, true, false, WrapFault::None).await;
            harness.cleanup().await?;
            result
        })
    })
}

async fn scenario(
    h: &Harness,
    cask: bool,
    snowman: bool,
    store: bool,
    handles: bool,
    fault: WrapFault,
) -> TestResult {
    super::reset();
    let evidence = RecoverySource::start(h).await?;
    if handles {
        use crate::foundation::admission_authority_publication::{
            AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
        };

        let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
        let mut runtime = super::fresh_fixture::fresh::Source::new(now)?;
        runtime
            .rows
            .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
        h.root
            .publish_runtime_readiness(
                &h.node,
                &AdmissionAuthorityPublicationV1::prepare(&runtime, now).map_err(debug)?,
            )
            .await.map_err(debug)?;
    } else {
        prepare_owned_session(h).await?;
    }
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let base = Dependencies::new()?;
    let reconnects = matches!(
        fault,
        WrapFault::CommitAckLost
            | WrapFault::CommittedBeforeAclEdit
            | WrapFault::PreflightRead
            | WrapFault::DispenserLostAck
    );
    let world = if handles || reconnects {
        super::house_wrap_fixtures::walkable_house_bundle(
            base.admitted.world_id,
            base.admitted.channel_id,
        )?
    } else {
        wrap_bundle(base.admitted.world_id, base.admitted.channel_id)?
    };
    let (controller, native_pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(
            base.admitted.world_id,
            None,
        );
    let active = controller.active().ok_or("active content")?;
    let room = if reconnects {
        native_pin.qualified_room().clone()
    } else {
        base.room
    };
    let cells = world.movement_cells(room.movement_cells()).map_err(debug)?;
    if handles || reconnects {
        super::tutorial_vitals_fixture::publish_native_activation(h, &native_pin).await?;
    }
    if handles {
        super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
        super::tutorial_vitals_fixture::native_asset_revisions(h, active).await?;
    }
    if reconnects {
        // The House placement read needs the existing equipment owner even when empty.
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
    }
    let (client_digest, frame_digest) = if reconnects {
        (
            native_pin.identity().client_artifact_digest(),
            native_pin.frame_binding().digest(),
        )
    } else {
        ([2; 32], [3; 32])
    };
    let pin = ChannelContentPin::from_activation(
        base.admitted.world_id,
        1,
        active.identity().server_artifact_digest(),
        client_digest,
        frame_digest,
        [4; 32],
        (32309, 32805, 7),
    );
    let deps = Dependencies::with_content(pin, room, base.spells)?;
    let mut owner = deps.owner(h, &authority);
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    owner.active_generation = Some(active);
    if handles {
        // This fixture has a House session and no offline-training progression policy.
        std::sync::Arc::get_mut(&mut owner.states)
            .ok_or("isolated House fixture state")?
            .training
            .config = None;
    }
    // This fixture boots the bounded command set it will carry through the real handoff.
    const OFFERS: &[crate::gameplay_transport::capabilities::OfferedCapability] = &[
        crate::gameplay_transport::capabilities::OfferedCapability {
            id: 4,
            requires: &[6],
        },
        crate::gameplay_transport::capabilities::OfferedCapability {
            id: 6,
            requires: &[],
        },
        crate::gameplay_transport::capabilities::OfferedCapability {id:15,requires:&[4]},
        crate::gameplay_transport::capabilities::OfferedCapability {
            id: 49,
            requires: &[],
        },
        crate::gameplay_transport::capabilities::OfferedCapability {
            id: 86,
            requires: &[],
        },
        crate::gameplay_transport::capabilities::OfferedCapability {
            id: 207,
            requires: &[49],
        },
        crate::gameplay_transport::capabilities::OfferedCapability {
            id: 508,
            requires: &[4, 6],
        },
    ];
    let (required, offers): (&[u32], &[_]) = if handles || cask {
        (
            &[11, 18, 30],
            crate::gameplay_transport::world_required_capabilities::offered_for_scope(
                true,
                Some(active),
            ),
        )
    } else {
        (&[], OFFERS)
    };
    owner.required_capabilities = crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
        required,
        crate::foundation::RuntimeScopeRefV1::channel(deps.admitted.world_id, deps.admitted.channel_id),
        1,
        "policy-1",
        crate::gameplay_transport::store::with_store_offer(offers, store),
    ).map_err(debug)?;

    if !handles {
        deps.initialize(&owner).await;
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 32309,
                    y: 32805,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                deps.admitted.game_session_id,
                CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                    .map_err(debug)?,
            )
            .map_err(debug)?;
    }
    sqlx::query(include_str!(
        "../../../../../../apps/game-server/tests/support/owned_house_fixture.sql"
    ))
    .bind(id(42).as_slice())
    .bind(HOUSE)
    .bind(id(41).as_slice())
    .execute(&h.pool)
    .await?;
    sqlx::query("INSERT INTO game_control_house_scope_grants SELECT session_user,encode($1,'hex')::uuid,$2,1")
        .bind(id(42).as_slice()).bind(HOUSE).execute(&h.pool).await?;
    h.root
        .assign_house_scope(HouseScopeAssignmentRequest {
            operation_key: OperationKey::from_bytes([82; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            actor_role: "oteryn_test_admin".into(),
            command: HouseScopeAssignmentCommand::Assign {
                house: HouseId::new(deps.admitted.world_id, HOUSE).ok_or("house")?,
                target: h.node.fact(),
            },
        })
        .await
        .map_err(debug)?;
    let store_ledger = if store {
        use super::store_fixtures::{FakePlatform, Ledger, uuid};
        use crate::native_admission_source::store::StoreClient;
        use std::sync::{Arc, Mutex};
        let ledger = Arc::new(Mutex::new(Ledger {
            balance: 60,
            world: uuid(deps.admitted.world_id.as_bytes()),
            ..Ledger::default()
        }));
        owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
            Box::new(FakePlatform(ledger.clone())),
            "oteryn-game/store-consumer".into(),
        ))));
        Some(ledger)
    } else { None };
    let mut admitted = if handles {
        admit_catalogue_client(&owner).await?
    } else {
        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            if store {
                &[4, 6, 49, 86, 154, 207, 508]
            } else if cask {
                &[4, 6, 11, 15, 18, 30, 49, 86, 207]
            } else {
                &[4, 6, 49, 86, 207, 508]
            },
        )
        .ok_or("wrap offer")?;
        admitted
    };
    let request = wire::Request {
        action: wire::Action::Wrap,
        item: id(71),
        expected_revision: 1,
        acl_revision: 1,
        position: POSITION,
    };
    if handles {
        let (status, refusal, _) = furniture_query(&owner, &mut admitted, 1, 0).await?;
        assert_eq!(status, CommandStatus::Rejected);
        assert_eq!(
            wire::Reply::decode(&refusal),
            Some(wire::Reply::Refused(wire::Refusal::NotInHouse))
        );
    } else {
        assert_eq!(
            exchange(&owner, &mut admitted, 1, request).await?,
            (
                CommandStatus::Rejected,
                wire::Reply::Refused(wire::Refusal::NotInHouse)
            )
        );
    }
    let mut body = vec![8, 1, 18, HOUSE.len() as u8];
    body.extend(HOUSE.as_bytes());
    let (inside, _) = owner
        .transfer_house(admitted, 2, &body)
        .await
        .ok_or("house transfer outcome")?;
    let mut admitted = inside.ok_or("house transfer admission")?;

    if let Some(ledger) = store_ledger {
        use oteryn_protocol_oteryn::store;
        let command = super::store_fixtures::purchase_request(81, "store:exercise-sword", 25)?;
        let rows = super::store_fixtures::serve(&owner, &mut admitted, &[command]).await?;
        assert_eq!(ledger.lock().map_err(|_| "Store ledger")?.purchases, 0);
        assert_eq!(rows[0].0, CommandStatus::Accepted);
        assert_eq!(store::decode_purchase_result(&rows[0].1).map_err(debug)?.code,
            store::StorePurchaseCode::OfferUnavailable);
        return Ok(());
    }

    // NX-1 refresh must use the exact named-House owner, including on ordinary players.
    let house_fence = admitted.item_fence.ok_or("House item fence")?;
    let status = owner.root.staff_live_status(owner.character, owner.holder, house_fence).await.map_err(debug)?;
    assert_eq!(status, crate::durability::staff::StaffLiveStatus::default());
    let mut stale = house_fence;
    stale.connection_generation = crate::foundation::ConnectionGeneration::new(
        house_fence.connection_generation.get() + 1,
    ).map_err(debug)?;
    assert!(owner.root.staff_live_status(owner.character, owner.holder, stale).await.is_err());

    if cask {return house_cask(&owner,h,admitted,matches!(fault,WrapFault::DispenserLostAck)).await;}
    if reconnects {
        assert_on_house_entry_threshold(&owner, admitted).await?;
    }

    // Seed placed furniture and restore every constraint before commands.
    if !handles {
        super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    }
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',1,1,encode($4,'hex')::uuid)")
        .bind(id(71).as_slice()).bind(id(42).as_slice())
        .bind(if snowman { "oteryn:item.tibia.i10208" } else { "oteryn:item.tibia.i6355" })
        .bind(id(73).as_slice()).execute(&mut *tx).await?;
    let location: Vec<u8> = POSITION.iter().flat_map(|v| v.to_be_bytes()).collect();
    sqlx::query(
        "INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING",
    )
    .bind(id(42).as_slice())
    .bind(HOUSE)
    .bind(&location)
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_item_house_interior_locations VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,1,encode($5,'hex')::uuid)")
        .bind(id(71).as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(&location).bind(id(74).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,reclaim_subject_character_id,placement_transaction_id,provenance_revision) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($5,'hex')::uuid,1)")
        .bind(id(71).as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(id(41).as_slice()).bind(id(74).as_slice()).execute(&mut *tx).await?;
    // This donor wrap target has no XML name. The panel must still advertise
    // the real festive table using its current, source-qualified display name.
    let mut festive_position = POSITION;
    festive_position[0] += 1;
    let festive_position:Vec<u8>=festive_position.iter().flat_map(|v|v.to_be_bytes()).collect();
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i30231','definition-r1',1,1,encode($3,'hex')::uuid)")
        .bind(id(75).as_slice()).bind(id(42).as_slice()).bind(id(76).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING")
        .bind(id(42).as_slice()).bind(HOUSE).bind(&festive_position).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_house_interior_locations VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,1,encode($5,'hex')::uuid)")
        .bind(id(75).as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(&festive_position).bind(id(77).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,reclaim_subject_character_id,placement_transaction_id,provenance_revision) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($5,'hex')::uuid,1)")
        .bind(id(75).as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(id(41).as_slice()).bind(id(77).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    admitted.continuity.next_command_id = 1;
    if handles {
        return catalogue_handles(&owner, h, admitted, request).await;
    }
    if snowman {
        return snowman_unwraps(&owner, h, &mut admitted, request).await;
    }
    if matches!(fault, WrapFault::PreflightRead) {
        // Only the kit-target preflight reads this relation for this command.
        sqlx::query("ALTER TABLE game_house_furniture_kit_origins RENAME TO unavailable_kit_origins")
            .execute(&h.pool)
            .await?;
        let refused = Box::pin(exchange(&owner, &mut admitted, 1, request)).await;
        sqlx::query("ALTER TABLE unavailable_kit_origins RENAME TO game_house_furniture_kit_origins")
            .execute(&h.pool)
            .await?;
        assert_custody(h, "oteryn:item.tibia.i6355", true).await?;
        assert_eq!(
            refused?,
            (CommandStatus::Rejected, wire::Reply::Refused(wire::Refusal::Stale))
        );
        assert_eq!(admitted.continuity.next_command_id, 2);
        assert!(owner.states.command_ingress.resumable(&admitted));
        assert_eq!(
            Box::pin(exchange(&owner, &mut admitted, 1, request)).await?,
            (CommandStatus::DuplicateReplay, wire::Reply::Refused(wire::Refusal::Stale))
        );
        assert_eq!(
            Box::pin(exchange(&owner, &mut admitted, 2, request)).await?,
            (CommandStatus::Accepted, wire::Reply::Committed(2))
        );
        return assert_custody(h, "oteryn:item.tibia.i6371", false).await;
    }
    if reconnects {
        return Box::pin(resume_lost_wrap(h, &owner, admitted, request, fault)).await;
    }
    if matches!(fault, WrapFault::ContendedReceipt) {
        return Box::pin(wrap_while_receipt_contended(h, &owner, admitted, request)).await;
    }
    if matches!(
        fault,
        WrapFault::StatementRefusedOnce | WrapFault::StatementFails
    ) {
        // A sequence keeps its value when the refused attempt rolls back.
        sqlx::raw_sql(
            "CREATE SEQUENCE wrap_statement_attempt;
             CREATE FUNCTION wrap_statement_fault() RETURNS trigger LANGUAGE plpgsql AS
             $$ BEGIN
                IF TG_ARGV[0] = '23514' THEN
                    PERFORM nextval('wrap_statement_attempt');
                    RAISE EXCEPTION 'wrap statement failed' USING ERRCODE = '23514';
                END IF;
                IF nextval('wrap_statement_attempt') = 1 THEN
                    RAISE EXCEPTION 'could not obtain lock' USING ERRCODE = '55P03';
                END IF;
                RETURN NEW;
             END $$;",
        )
        .execute(&h.pool)
        .await?;
        let refused_once = matches!(fault, WrapFault::StatementRefusedOnce);
        sqlx::raw_sql(if refused_once {
            "CREATE TRIGGER wrap_statement_fault BEFORE INSERT ON game_house_furniture_wrap_receipts
             FOR EACH ROW EXECUTE FUNCTION wrap_statement_fault('55P03')"
        } else {
            "CREATE TRIGGER wrap_statement_fault BEFORE INSERT ON game_house_furniture_wrap_receipts
             FOR EACH ROW EXECUTE FUNCTION wrap_statement_fault('23514')"
        })
        .execute(&h.pool)
        .await?;
        let first = exchange(&owner, &mut admitted, 1, request).await;
        sqlx::query("DROP TRIGGER wrap_statement_fault ON game_house_furniture_wrap_receipts")
            .execute(&h.pool)
            .await?;
        let attempts: i64 = sqlx::query_scalar("SELECT last_value FROM wrap_statement_attempt")
            .fetch_one(&h.pool)
            .await?;
        if refused_once {
            assert_eq!(first?, (CommandStatus::Accepted, wire::Reply::Committed(2)));
            assert_eq!(attempts, 2, "the refused statement is repeated once");
        } else {
            assert_custody(h, "oteryn:item.tibia.i6355", true).await?;
            assert_eq!(
                first?,
                (
                    CommandStatus::Rejected,
                    wire::Reply::Refused(wire::Refusal::Stale)
                )
            );
            assert_eq!(attempts, 1, "a failure that cannot pass is not repeated");
            assert!(owner.states.command_ingress.resumable(&admitted));
            assert_eq!(
                exchange(&owner, &mut admitted, 2, request).await?,
                (CommandStatus::Accepted, wire::Reply::Committed(2))
            );
        }
        return assert_custody(h, "oteryn:item.tibia.i6371", false).await;
    }
    if matches!(fault, WrapFault::CommitRollback) {
        sqlx::raw_sql(
            "CREATE SEQUENCE wrap_commit_attempt;
             CREATE FUNCTION wrap_timeout_at_commit() RETURNS trigger LANGUAGE plpgsql AS
             $$ BEGIN
                PERFORM nextval('wrap_commit_attempt');
                RAISE EXCEPTION 'transaction timeout' USING ERRCODE = '25P04';
             END $$;
             CREATE CONSTRAINT TRIGGER wrap_timeout_at_commit
             AFTER INSERT ON game_house_furniture_wrap_receipts DEFERRABLE INITIALLY DEFERRED
             FOR EACH ROW EXECUTE FUNCTION wrap_timeout_at_commit();",
        )
        .execute(&h.pool)
        .await?;
        let refused = exchange(&owner, &mut admitted, 1, request).await;
        sqlx::query("DROP TRIGGER wrap_timeout_at_commit ON game_house_furniture_wrap_receipts")
            .execute(&h.pool)
            .await?;
        assert!(
            sqlx::query_scalar::<_, bool>("SELECT is_called FROM wrap_commit_attempt")
                .fetch_one(&h.pool)
                .await?,
            "the deferred trigger must reach COMMIT"
        );
        assert_custody(h, "oteryn:item.tibia.i6355", true).await?;
        assert_eq!(
            refused?,
            (CommandStatus::Rejected, wire::Reply::Refused(wire::Refusal::Stale))
        );
        assert!(owner.states.command_ingress.resumable(&admitted));
        assert_eq!(
            exchange(&owner, &mut admitted, 2, request).await?,
            (CommandStatus::Accepted, wire::Reply::Committed(2))
        );
        return assert_custody(h, "oteryn:item.tibia.i6371", false).await;
    }
    assert_eq!(
        exchange_checked(&owner, &mut admitted, 1, request, true).await?,
        (CommandStatus::Accepted, wire::Reply::Committed(2))
    );
    assert_custody(h, "oteryn:item.tibia.i6371", false).await?;
    let query_command = admitted.continuity.next_command_id;
    let (status, catalogue, _) = furniture_query(&owner, &mut admitted, query_command, 0).await?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(catalogue.first(), Some(&7), "native furniture catalogue must be served by the real House owner");
    let catalogue=wire::Catalogue::decode(&catalogue).ok_or("native catalogue codec")?;
    assert_eq!(catalogue.acl_revision,1);
    assert_eq!(catalogue.entries.len(),2);
    assert!(catalogue.entries.iter().any(|entry|entry.item==id(75) && entry.action==wire::Action::Wrap && entry.name=="festive table"));
    assert_eq!((catalogue.entries[0].item,catalogue.entries[0].revision,catalogue.entries[0].action),(id(71),2,wire::Action::Unwrap));
    assert!(catalogue.entries[0].name.contains("oven"));
    // New composed owner / command directory forces durable replay, bypassing cached ingress.
    drop(owner);
    let mut owner = deps.owner(h, &authority);
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    owner.active_generation = Some(active);
    admitted.continuity.next_command_id = 1;
    assert_eq!(
        exchange(&owner, &mut admitted, 1, request).await?.1,
        wire::Reply::Committed(2)
    );
    assert_custody(h, "oteryn:item.tibia.i6371", false).await?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        exchange(
            &owner,
            &mut admitted,
            command,
            wire::Request {
                item: id(70),
                ..request
            }
        )
        .await?
        .1,
        wire::Reply::Refused(wire::Refusal::NotWrapable)
    );
    let access_body: String = sqlx::query_scalar(
        "SELECT pg_get_functiondef('game_house_access(uuid,text,uuid)'::regprocedure)",
    )
    .fetch_one(&h.pool)
    .await?;
    sqlx::raw_sql("CREATE OR REPLACE FUNCTION game_house_access(p_world_id UUID,p_house_key TEXT,p_character_id UUID) RETURNS TABLE(role TEXT,content_fenced BOOLEAN,acl_revision NUMERIC,guild_revisions JSONB) LANGUAGE sql AS $$ SELECT 'GUEST'::text,false,1::numeric,NULL::jsonb $$").execute(&h.pool).await?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        exchange(
            &owner,
            &mut admitted,
            command,
            wire::Request {
                expected_revision: 2,
                action: wire::Action::Unwrap,
                ..request
            }
        )
        .await?
        .1,
        wire::Reply::Refused(wire::Refusal::NoAccess)
    );
    // Restores only the function definition read from this isolated test database.
    sqlx::raw_sql(sqlx::AssertSqlSafe(access_body))
        .execute(&h.pool)
        .await?;
    let unwrap = wire::Request {
        action: wire::Action::Unwrap,
        expected_revision: 2,
        ..request
    };
    for (bad, refusal) in [
        (
            wire::Request {
                acl_revision: 2,
                ..unwrap
            },
            wire::Refusal::Stale,
        ),
        (
            wire::Request {
                position: [0, 0, 7],
                ..unwrap
            },
            wire::Refusal::Blocked,
        ),
    ] {
        let command = admitted.continuity.next_command_id;
        assert_eq!(
            exchange(&owner, &mut admitted, command, bad).await?.1,
            wire::Reply::Refused(refusal)
        );
    }
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        exchange_checked(&owner, &mut admitted, command, unwrap, true)
            .await?
            .1,
        wire::Reply::Committed(3)
    );
    assert_custody(h, "oteryn:item.tibia.i6355", true).await?;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_house_furniture_wrap_receipts")
            .fetch_one(&h.pool)
            .await?,
        2
    );
    Ok(())
}

async fn admit_catalogue_client(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult<AdmittedSession> {
    use crate::foundation::{AuthenticatedTransportRefV1, GameSessionId};
    use crate::gameplay_transport::connection::{ConnectionIdentifiers, admit_frame};
    use oteryn_protocol_oteryn::{
        ClientBootstrapValue, decode_server_accepted, encode_client_bootstrap,
    };

    struct FreshIds;
    impl ConnectionIdentifiers for FreshIds {
        fn game_session_id(&self) -> Option<GameSessionId> {
            GameSessionId::decode(&id(90)).ok()
        }

        fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
            AuthenticatedTransportRefV1::decode(&[90; 16]).ok()
        }
    }

    let token = RecoverySource::fresh_token(90)?;
    let frame = encode_client_bootstrap(&ClientBootstrapValue {
        schema_revision: 1,
        character_id: CharacterId::decode(&id(41)).map_err(debug)?,
        admission_material: token.as_bytes(),
        client_build_id: "house-wrap-click",
        supported_capabilities: &[
            4,
            6,
            11,
            15,
            18,
            30,
            49,
            86,
            207,
            wire::CAPABILITY_HOUSE_WRAP_CATALOGUE_HANDLES_V1,
        ],
    })?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let admitted = admit_frame(&mut server, &frame, owner, &FreshIds)
        .await
        .map_err(|error| format!("catalogue client admission: {error:?}"))?;
    assert!(
        matches!(admitted.first_entry, FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled),
        "catalogue client must be playable after bootstrap: {:?}",
        admitted.first_entry
    );
    let bytes = super::item_look_fixtures::read_frame(&mut client).await?;
    let envelope = decode_wire_envelope(&bytes)?;
    assert_eq!(envelope.message_type(), MessageType::ServerAccepted);
    assert!(
        decode_server_accepted(envelope.payload())?
            .selected_capabilities
            .contains(&wire::CAPABILITY_HOUSE_WRAP_CATALOGUE_HANDLES_V1)
    );
    Ok(admitted)
}

async fn catalogue_handles(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    wrap: wire::Request,
) -> TestResult {
    use oteryn_protocol_oteryn::world_map::{self, MapOrigin};

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let exercise = async move {
        send_wrap_command(&mut client, admitted, 1, &[3, 0, 0]).await?;
        let mut clicked = None;
        let catalogue = loop {
            let bytes = super::item_look_fixtures::read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&bytes)?;
            if envelope.message_type() == MessageType::SnapshotChunk {
                for domain in oteryn_protocol_oteryn::decode_snapshot_chunk(envelope.payload())?.1 {
                    if domain.domain_id == world_map::STATE_DOMAIN_WORLD_MAP_VIEW {
                        let map =
                            world_map::decode_world_map_snapshot(domain.payload).map_err(debug)?;
                        clicked = map
                            .tiles
                            .iter()
                            .find(|tile| {
                                [
                                    tile.position.x,
                                    tile.position.y,
                                    i32::from(tile.position.floor),
                                ] == POSITION
                            })
                            .and_then(|tile| {
                                tile.items.iter().find_map(|item| match item.origin {
                                    MapOrigin::Handle(handle) => Some(handle),
                                    _ => None,
                                })
                            });
                    }
                }
            }
            if envelope.message_type() == MessageType::CommandResult {
                let result = decode_command_result(envelope.payload())?;
                assert_eq!(result.command_id, 1);
                assert_eq!(result.status, CommandStatus::Accepted);
                break wire::Catalogue::decode_with_handles(result.payload)
                    .ok_or("negotiated catalogue")?;
            }
        };
        let (catalogue, handles) = catalogue;
        let clicked = clicked.ok_or("clickable oven in map view")?;
        let index = handles
            .iter()
            .position(|handle| *handle == Some(clicked))
            .ok_or("clicked oven in catalogue")?;
        let selected = catalogue.request(index).ok_or("selected oven")?;
        assert_eq!(
            (selected.item, selected.expected_revision, selected.action),
            (wrap.item, wrap.expected_revision, wrap.action)
        );

        // Change only the current tile, retaining the selected instance, revision,
        // House and ACL. Keep the same connection and its projected handle.
        let far = [32312_i32, POSITION[1], POSITION[2]];
        assert!(far[0].abs_diff(catalogue.position[0]) > 1);
        relocate_furniture(h, wrap.item, far).await?;

        let click = selected.encode_with_handle(clicked);
        send_wrap_command(&mut client, admitted, 2, &click).await?;
        assert_eq!(
            read_wrap_result(&mut client, 2).await?,
            (
                CommandStatus::Rejected,
                wire::Reply::Refused(wire::Refusal::Blocked)
            ),
            "the clicked item moved outside the player's reach"
        );
        assert_custody(h, "oteryn:item.tibia.i6355", true).await?;
        let receipts: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_house_furniture_wrap_receipts")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(receipts, 0);

        relocate_furniture(h, wrap.item, POSITION).await?;
        let foreign = catalogue
            .entries
            .iter()
            .position(|entry| entry.item == id(75))
            .and_then(|index| handles[index])
            .ok_or("other projected item")?;
        send_wrap_command(
            &mut client,
            admitted,
            3,
            &selected.encode_with_handle(foreign),
        )
        .await?;
        assert_eq!(
            read_wrap_result(&mut client, 3).await?,
            (
                CommandStatus::Rejected,
                wire::Reply::Refused(wire::Refusal::Stale)
            )
        );
        send_wrap_command(&mut client, admitted, 4, &click).await?;
        assert_eq!(
            read_wrap_result(&mut client, 4).await?,
            (CommandStatus::Accepted, wire::Reply::Committed(2))
        );
        client.shutdown().await?;
        assert_custody(h, "oteryn:item.tibia.i6371", false).await?;
        println!("PG_MARKER negotiated 737 refused a clicked item moved out of reach");
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let (_, result) = tokio::time::timeout(std::time::Duration::from_secs(20), async {
        tokio::join!(
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
            exercise
        )
    })
    .await?;
    result
}

async fn relocate_furniture(h: &Harness, item: [u8; 16], position: [i32; 3]) -> TestResult {
    let position: Vec<u8> = position
        .iter()
        .flat_map(|coordinate| coordinate.to_be_bytes())
        .collect();
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING",
    )
    .bind(id(42).as_slice())
    .bind(HOUSE)
    .bind(&position)
    .execute(&mut *tx)
    .await?;
    assert_eq!(
        sqlx::query("UPDATE game_item_house_interior_locations SET spatial_position=$1 WHERE item_instance_id=encode($2,'hex')::uuid")
            .bind(&position).bind(item.as_slice()).execute(&mut *tx).await?.rows_affected(),
        1
    );
    tx.commit().await?;
    Ok(())
}

async fn send_wrap_command(
    client: &mut tokio::io::DuplexStream,
    admitted: AdmittedSession,
    command_id: u64,
    payload: &[u8],
) -> TestResult {
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id,
            command_type: wire::COMMAND_WRAP,
            payload,
        },
    )?;
    crate::gameplay_transport::tcp_tls::write_frame(client, &frame).await?;
    Ok(())
}

async fn read_wrap_result(
    client: &mut tokio::io::DuplexStream,
    command: u64,
) -> TestResult<(CommandStatus, wire::Reply)> {
    let (status, payload) = read_command_result(client, command).await?;
    Ok((status, wire::Reply::decode(&payload).ok_or("wrap reply")?))
}

async fn read_command_result(
    client: &mut tokio::io::DuplexStream,
    command: u64,
) -> TestResult<(CommandStatus, Vec<u8>)> {
    loop {
        let bytes = super::item_look_fixtures::read_frame(client).await?;
        let envelope = decode_wire_envelope(&bytes)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            assert_eq!(result.command_id, command);
            return Ok((result.status, result.payload.to_vec()));
        }
    }
}

async fn wrap_while_receipt_contended(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    request: wire::Request,
) -> TestResult {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = Box::pin(serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS)).await;
        drop(server);
        end
    };
    let driving = async {
        // Mark first House input before taking a lock also used by that guard.
        send_wrap_command(&mut client, admitted, 1, &[]).await?;
        assert_eq!(
            read_command_result(&mut client, 1).await?,
            (CommandStatus::Rejected, Vec::new())
        );

        let mut blocker = h.pool.begin().await?;
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *blocker)
            .await?;
        sqlx::query("LOCK TABLE game_durability_admission_lifecycle_receipts IN ROW SHARE MODE")
            .execute(&mut *blocker)
            .await?;
        send_wrap_command(&mut client, admitted, 2, &request.encode()).await?;
        tokio::time::timeout(crate::durability::DB_PASS_DEADLINE, async {
            loop {
                let blocked: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM pg_locks WHERE NOT granted
                     AND relation='game_durability_admission_lifecycle_receipts'::regclass
                     AND mode='ExclusiveLock' AND $1=ANY(pg_blocking_pids(pid)))",
                )
                .bind(pid)
                .fetch_one(&h.pool)
                .await?;
                if blocked {
                    break Ok::<_, sqlx::Error>(());
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .map_err(|_| "wrap receipt never waited for the admission lock")??;
        blocker.rollback().await?;

        assert_eq!(
            read_wrap_result(&mut client, 2).await?,
            (CommandStatus::Accepted, wire::Reply::Committed(2))
        );
        send_wrap_command(&mut client, admitted, 3, &[]).await?;
        assert_eq!(
            read_command_result(&mut client, 3).await?,
            (CommandStatus::Rejected, Vec::new())
        );
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, result) = tokio::time::timeout(std::time::Duration::from_secs(20), async {
        tokio::join!(serving, driving)
    })
    .await?;
    result?;
    let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
        return Err(format!("House wrap ended with {end:?}").into());
    };
    assert_eq!(ended.continuity.next_command_id, 4);
    assert_custody(h, "oteryn:item.tibia.i6371", false).await
}

async fn snowman_unwraps(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: &mut AdmittedSession,
    wrap: wire::Request,
) -> TestResult {
    use super::achievement_granters::{assert_progress, seed_progress};
    let key = "oteryn:achievement/the_snowman";
    seed_progress(h, key, 98).await?;
    assert_eq!(exchange(owner, admitted, 1, wrap).await?.1, wire::Reply::Committed(2));
    assert_custody(h, "oteryn:item.tibia.i23398", false).await?;
    let unwrap = wire::Request {
        action: wire::Action::Unwrap,
        expected_revision: 2,
        ..wrap
    };
    let blocked = wire::Request { position: [0, 0, 7], ..unwrap };
    assert_eq!(
        exchange(owner, admitted, 2, blocked).await?.1,
        wire::Reply::Refused(wire::Refusal::Blocked)
    );
    assert_progress(h, key, 98, false, "oteryn:house-wrap").await?;
    assert_eq!(exchange(owner, admitted, 3, unwrap).await?.1, wire::Reply::Committed(3));
    assert_custody(h, "oteryn:item.tibia.i10208", true).await?;
    assert_eq!(
        owner.house_wrap(*admitted, 3, unwrap).await,
        Some(wire::Reply::Committed(3)),
        "bypass the ingress cache and reach the durable replay"
    );
    assert_progress(h, key, 99, false, "oteryn:house-wrap").await?;
    let wrap = wire::Request { expected_revision: 3, ..wrap };
    assert_eq!(exchange(owner, admitted, 4, wrap).await?.1, wire::Reply::Committed(4));
    let unwrap = wire::Request { expected_revision: 4, ..unwrap };
    assert_eq!(exchange(owner, admitted, 5, unwrap).await?.1, wire::Reply::Committed(5));
    let grant = assert_progress(h, key, 100, true, "oteryn:house-wrap").await?;
    let receipt: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(transaction_id) FROM game_house_furniture_wrap_receipts WHERE command_id=5",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(grant.as_ref().map(|(_, event, _)| event.as_slice()), Some(receipt.as_slice()));

    let wrap = wire::Request { expected_revision: 5, ..wrap };
    assert_eq!(exchange(owner, admitted, 6, wrap).await?.1, wire::Reply::Committed(6));
    use crate::content::{CollisionClass, LogicalCell};
    use crate::foundation::{LocalPosition, MovementFacing};
    let actor = admitted.runtime_actor.ok_or("House actor")?;
    let [x, y, z] = unwrap.position;
    let cells = owner.movement_cells();
    assert_eq!(
        cells.index().lookup(cells.scope(), LogicalCell { x, y, z }),
        Ok(CollisionClass::Walkable),
    );
    let state = {
        let mut runtime = owner.runtime.lock().await;
        let before = runtime.read_house_movement(actor, admitted.game_session_id).map_err(debug)?;
        let after = runtime.compare_move_house(
            &before,
            LocalPosition { x, y, floor: z.try_into()? },
            MovementFacing::East,
        ).map_err(debug)?;
        after.state().clone()
    };
    assert_eq!(
        [state.position.x, state.position.y, i32::from(state.position.floor)],
        unwrap.position
    );
    let on_actor = wire::Request { expected_revision: 6, ..unwrap };
    assert_eq!(
        exchange(owner, admitted, 7, on_actor).await?.1,
        wire::Reply::Refused(wire::Refusal::Blocked),
        "solid furniture must not be unwrapped under the House actor"
    );
    assert_custody(h, "oteryn:item.tibia.i23398", false).await?;
    Ok(())
}

async fn assert_custody(h: &Harness, key: &str, house: bool) -> TestResult {
    let (stored,placed,carried):(String,bool,bool)=sqlx::query_as("SELECT definition_production_key,EXISTS(SELECT 1 FROM game_item_house_interior_locations WHERE item_instance_id=i.item_instance_id),EXISTS(SELECT 1 FROM game_item_container_entries WHERE item_instance_id=i.item_instance_id) FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(71).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!((stored.as_str(), placed, carried), (key, house, !house));
    let mint: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(minted_transaction_id) FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(71).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(mint, id(73));

    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_instances")
            .fetch_one(&h.pool)
            .await?,
        3
    );
    Ok(())
}
async fn resume_lost_wrap(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    request: wire::Request,
    fault: WrapFault,
) -> TestResult {
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::connection::ControlLossResult;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    let command = admitted.continuity.next_command_id;
    let reference = CommandRef::new(
        admitted.game_session_id,
        CommandId::new(command).map_err(debug)?,
    );
    let committed = matches!(fault, WrapFault::CommittedBeforeAclEdit);
    let result = if committed {
        let (result, stalled) =
            crate::durability::house_wrap::with_house_wrap_stalled_commit_response(Box::pin(
                exchange(owner, &mut admitted, command, request),
            ))
            .await;
        assert!(stalled, "the wrap must commit before losing its response");
        result
    } else {
        let armed = Arc::new(AtomicBool::new(true));
        let result = crate::durability::house_wrap::with_house_wrap_commit_transport_loss(
            Arc::clone(&armed),
            Box::pin(exchange(owner, &mut admitted, command, request)),
        )
        .await;
        assert!(!armed.load(Ordering::Acquire), "the wrap must reach COMMIT");
        result
    };
    let error = result.expect_err("a failed wrap must withhold the reply");
    assert!(error.to_string().contains("AdmittedThenDisconnected"), "{error}");
    assert!(owner.states.command_ingress.pending_reconciliation(reference));
    let (key, in_house, expected_reply) = if committed {
        (
            "oteryn:item.tibia.i6371",
            false,
            wire::Reply::Committed(request.expected_revision + 1),
        )
    } else {
        (
            "oteryn:item.tibia.i6355",
            true,
            wire::Reply::Refused(wire::Refusal::Stale),
        )
    };
    assert_custody(h, key, in_house).await?;
    h.root.await_ready().await?;
    if committed {
        // The management receipt needs the session while it is still active.
        edit_wrap_guest_list(h, &admitted, command + 1, request.acl_revision).await?;
    }
    assert_eq!(
        owner
            .lose_control(admitted, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    if committed || matches!(fault, WrapFault::CommitAckLost) {
        let armed = Arc::new(AtomicBool::new(true));
        assert_eq!(
            crate::durability::with_commit_transport_loss(
                Arc::clone(&armed),
                owner.recover_pending_use_receipt(&admitted),
            )
            .await,
            None
        );
        assert!(
            !armed.load(Ordering::Acquire),
            "the wrap receipt must reach its read boundary"
        );
        assert!(owner.states.command_ingress.pending_reconciliation(reference));
    }
    let (successor, reply) = super::item_mutation_receipt::resume_replay_command(
        owner,
        admitted,
        reference,
        wire::COMMAND_WRAP,
        &request.encode(),
        admitted.continuity.server_sequence,
    )
    .await?;
    assert_on_house_entry_threshold(owner, successor).await?;
    assert_eq!(wire::Reply::decode(&reply), Some(expected_reply));
    assert!(!owner.states.command_ingress.pending_reconciliation(reference));
    assert_custody(h, key, in_house).await
}

async fn edit_wrap_guest_list(
    h: &Harness,
    admitted: &AdmittedSession,
    command: u64,
    original_acl: u64,
) -> TestResult {
    // Seed a guest-list edit through the ACL triggers. Adding the owner to
    // the guest list leaves their effective OWNER grant unchanged.
    let session = admitted.game_session_id.as_bytes().as_slice();
    let command = command.to_string();
    let mut tx = h.pool.begin().await?;
    sqlx::query(
        "WITH edit AS (
            INSERT INTO game_house_management_receipts(
                game_session_id,command_id,character_id,world_id,house_key,
                request_binding,result_revision,action_kind,list_key)
            SELECT encode($1,'hex')::uuid,$2::text::numeric,owner_character_id,world_id,house_key,
                   decode(repeat('01',32),'hex'),acl_revision+1,1,'guest'
            FROM game_house_properties
            WHERE world_id=encode($3,'hex')::uuid AND house_key=$4 AND acl_revision=$5::text::numeric
            RETURNING world_id,house_key,list_key,character_id
         )
         INSERT INTO game_house_acl_entries(world_id,house_key,list_key,character_id)
         SELECT world_id,house_key,list_key,character_id FROM edit",
    )
    .bind(session)
    .bind(&command)
    .bind(admitted.world_id.as_bytes().as_slice())
    .bind(HOUSE)
    .bind(original_acl.to_string())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "SELECT game_house_management_acl_advance(encode($1,'hex')::uuid,$2::text::numeric)",
    )
    .bind(session)
    .bind(&command)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: u64,
    request: wire::Request,
) -> TestResult<(CommandStatus, wire::Reply)> {
    exchange_checked(owner, admitted, command, request, false).await
}
async fn exchange_checked(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: u64,
    request: wire::Request,
    expect_delta: bool,
) -> TestResult<(CommandStatus, wire::Reply)> {
    let body = request.encode();
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id: command,
            command_type: wire::COMMAND_WRAP,
            payload: &body,
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    if expect_delta {
        let serving = async {
            let end = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
            drop(server);
            end
        };
        let reading = async {
            let mut before = None;
            let mut reply = None;
            let mut inventory_delta = false;
            let fields = oteryn_protocol_oteryn::world_spatial_entities::EntityFields::selected(
                admitted.continuity.selected_capabilities.as_slice(),
            );
            loop {
                let bytes = super::item_look_fixtures::read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&bytes)?;
                match envelope.message_type() {
                    MessageType::CommandResult => {
                        let result = decode_command_result(envelope.payload()).map_err(debug)?;
                        reply = Some((
                            result.status,
                            wire::Reply::decode(result.payload).ok_or("wrap result")?,
                        ));
                    }
                    MessageType::StateDelta => {
                        let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())
                            .map_err(debug)?;
                        inventory_delta |= delta.domain_id
                            == oteryn_protocol_oteryn::item_view::STATE_DOMAIN_CHARACTER_INVENTORY;
                        if delta.domain_id != 1 || delta.delta_type != 2 {
                            continue;
                        }
                        use oteryn_protocol_oteryn::world_spatial_entities::{
                            self as spatial, DeltaSidecar,
                        };
                        let (_, _, Some(DeltaSidecar::InventoryCapacity(capacity))) =
                            spatial::decode_world_spatial_entities_delta_with_sidecar(
                                delta.payload,
                                fields,
                            )
                            .map_err(debug)?
                        else {
                            continue;
                        };
                        if let Some((initial, at)) = before {
                            let initial: oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity = initial;
                            match request.action {
                                wire::Action::Wrap => assert!(capacity.free < initial.free),
                                wire::Action::Unwrap => assert!(capacity.free > initial.free),
                            }
                            let at: std::time::Instant = at;
                            assert!(
                                at.elapsed() < std::time::Duration::from_secs(4),
                                "wrap waited for periodic capacity refresh"
                            );
                            assert!(
                                inventory_delta,
                                "committed House conversion must publish inventory delta"
                            );
                            client.shutdown().await?;
                            return reply.ok_or_else(|| "wrap result before capacity".into());
                        }
                        before = Some((capacity, std::time::Instant::now()));
                        crate::gameplay_transport::tcp_tls::write_frame(&mut client, &frame)
                            .await?;
                    }
                    _ => {}
                }
            }
        };
        let (end, result) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            tokio::join!(serving, reading)
        })
        .await?;
        if let ConnectionEnd::AdmittedThenDisconnected(current)
        | ConnectionEnd::AdmittedThenClosed(current, _) = end
        {
            *admitted = current;
        }
        return result;
    }
    client
        .write_all(&(frame.len() as u32).to_be_bytes())
        .await?;
    client.write_all(&frame).await?;
    client.shutdown().await?;
    let end = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
    drop(server);
    let mut bytes = Vec::new();
    client.read_to_end(&mut bytes).await?;
    if let ConnectionEnd::AdmittedThenDisconnected(current)
    | ConnectionEnd::AdmittedThenClosed(current, _) = &end
    {
        *admitted = *current;
    }
    let mut cursor = 0;
    let mut reply = None;
    while cursor < bytes.len() {
        let n = u32::from_be_bytes(bytes[cursor..cursor + 4].try_into()?) as usize;
        let envelope = decode_wire_envelope(&bytes[cursor + 4..cursor + 4 + n]).map_err(debug)?;
        cursor += 4 + n;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            reply = Some((
                result.status,
                wire::Reply::decode(result.payload).ok_or("wrap result")?,
            ));
        }
    }
    reply.ok_or_else(|| format!("wrap command {command}: {end:?}").into())
}

async fn furniture_query(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: u64,
    page: u16,
) -> TestResult<(
    CommandStatus,
    Vec<u8>,
    Vec<oteryn_protocol_oteryn::world_map::MapTile>,
)> {
    let body = [3, page.to_be_bytes()[0], page.to_be_bytes()[1]];
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id: command,
            command_type: wire::COMMAND_WRAP,
            payload: &body,
        },
    )?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    client.shutdown().await?;
    let end = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
    drop(server);
    if let ConnectionEnd::AdmittedThenDisconnected(current)
    | ConnectionEnd::AdmittedThenClosed(current, _) = end
    {
        *admitted = current;
    }
    let mut bytes = Vec::new();
    client.read_to_end(&mut bytes).await?;
    let mut at = 0;
    let mut tiles = Vec::new();
    while at < bytes.len() {
        let count = u32::from_be_bytes(bytes[at..at + 4].try_into()?) as usize;
        let envelope = decode_wire_envelope(&bytes[at + 4..at + 4 + count])?;
        at += 4 + count;
        if envelope.message_type() == MessageType::SnapshotChunk {
            use oteryn_protocol_oteryn::{decode_snapshot_chunk, world_map};
            for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                if domain.domain_id == world_map::STATE_DOMAIN_WORLD_MAP_VIEW {
                    tiles = world_map::decode_world_map_snapshot(domain.payload)
                        .map_err(debug)?
                        .tiles;
                }
            }
        }
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            return Ok((result.status, result.payload.to_vec(), tiles));
        }
    }
    Err("missing furniture catalogue result".into())
}

async fn house_cask(owner:&ComposedFreshAdmission<'_, '_, '_>,h:&Harness,mut admitted:AdmittedSession,lost_ack:bool)->TestResult {
    use oteryn_protocol_oteryn::world_object::{UseIntent,UseTarget,MapUseTarget,UseDisposition};
    use crate::gameplay_transport::item_view::ItemKey;
    // Historical fixture with real named-House placement/provenance and a partial counter.
    super::item_look_fixtures::seed_main_backpack(h,&[("oteryn:item.tibia.i283",2),("oteryn:item.tibia.i283",2),("oteryn:item.tibia.i25904",1)]).await?;
    let mut tx=h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i25880','definition-r1',1,1,game_character_uuid_v7())")
        .bind(id(80).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
    let position:Vec<u8>=POSITION.iter().flat_map(|value|value.to_be_bytes()).collect();
    sqlx::query("INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING")
        .bind(id(42).as_slice()).bind(HOUSE).bind(&position).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_house_interior_locations VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,1,encode($5,'hex')::uuid)")
        .bind(id(80).as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(&position).bind(id(81).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,reclaim_subject_character_id,placement_transaction_id,provenance_revision) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($5,'hex')::uuid,1)")
        .bind(id(80).as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(id(41).as_slice()).bind(id(81).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_timed_states(item_instance_id,charges,state_revision) VALUES(encode($1,'hex')::uuid,3,1)")
        .bind(id(80).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_timed_definitions VALUES('Item','oteryn:item.tibia.i25904','definition-r1',500,NULL,false) ON CONFLICT DO NOTHING").execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_timed_states(item_instance_id,charges,state_revision) VALUES(encode($1,'hex')::uuid,498,1)").bind(id(73).as_slice()).execute(&mut *tx).await?;
    let mut keg_position=POSITION;keg_position[0]+=1;
    let keg_position:Vec<u8>=keg_position.iter().flat_map(|value|value.to_be_bytes()).collect();
    sqlx::query("INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING").bind(id(42).as_slice()).bind(HOUSE).bind(&keg_position).execute(&mut *tx).await?;
    tx.commit().await?;
    charged_wrap::roundtrip(owner,h,&mut admitted).await?;
    house_keg_custody(owner,h,admitted,keg_position).await?;
    let intent=UseIntent{target:UseTarget::Item(std::num::NonZeroU64::new(1).ok_or("flask handle")?),use_with:None,
        use_with_map_item:Some(MapUseTarget::Item(std::num::NonZeroU64::new(2).ok_or("cask handle")?)),use_with_position:None};
    if lost_ack {
        use crate::foundation::{CommandId,CommandRef};
        use crate::gameplay_transport::{connection::{ConnectionEnd,IDLE_LIVENESS,serve_admitted},session_ingress::UseReceipt};
        use crate::gameplay_transport::tcp_tls::{read_frame,write_frame};
        use oteryn_protocol_oteryn::{MessageType,decode_snapshot_chunk,decode_wire_envelope,item_view,world_map};
        let command_id=admitted.continuity.next_command_id;
        let last_sequence=admitted.continuity.server_sequence;
        let native=owner.active_generation.and_then(|generation|generation.native_gameplay()).ok_or("native dispenser definitions")?;
        let index=native.item_index().ok_or("native dispenser item index")?;
        let flask_definition=index.definition_ref("Item","oteryn:item.tibia.i283","definition-r1").ok_or("flask definition")?;
        let cask_definition=index.definition_ref("Item","oteryn:item.tibia.i25880","definition-r1").ok_or("cask definition")?;
        let previous_handle=admitted.continuity.item_view.handle_counter;
        let (mut server,mut client)=tokio::io::duplex(1<<20);
        let serving=owner.with_dispenser_lost_ack(async {
            let end=serve_admitted(&mut server,admitted,owner,IDLE_LIVENESS).await;
            drop(server);
            end
        });
        let driving=async {
            let mut flask=None;
            let mut cask=None;
            loop {
                let frame=read_frame(&mut client).await?;
                let envelope=decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type()==MessageType::SnapshotChunk {
                    for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                        if domain.domain_id==item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                            let inventory=item_view::decode_character_inventory(domain.payload).map_err(debug)?;
                            flask=inventory.entries.into_iter().find(|entry|entry.item_definition_ref==flask_definition).map(|entry|entry.handle).or(flask);
                        } else if domain.domain_id==world_map::STATE_DOMAIN_WORLD_MAP_VIEW {
                            let snapshot=world_map::decode_world_map_snapshot(domain.payload).map_err(debug)?;
                            cask=snapshot.tiles.into_iter().filter(|tile|tile.position.x==POSITION[0]&&tile.position.y==POSITION[1]&&i32::from(tile.position.floor)==POSITION[2]).flat_map(|tile|tile.items).find_map(|item|match (item.definition,item.origin) {
                                (world_map::MapDefinition::Item(definition),world_map::MapOrigin::Handle(handle)) if definition==cask_definition=>Some(handle),
                                _=>None,
                            }).or(cask);
                        }
                    }
                }
                if envelope.message_type()==MessageType::SnapshotCommit {break;}
            }
            let flask=flask.ok_or("current House snapshot flask handle")?;
            let cask=cask.ok_or("current House snapshot cask handle")?;
            assert!(flask.get()>previous_handle&&cask.get()>previous_handle,"House snapshot allocates both live handles after carried continuity");
            let intent=UseIntent{target:UseTarget::Item(flask),use_with:None,use_with_map_item:Some(MapUseTarget::Item(cask)),use_with_position:None};
            let payload=oteryn_protocol_oteryn::world_object::encode_item_use_intent(&intent).map_err(debug)?;
            let frame=oteryn_protocol_oteryn::encode_client_command(admitted.continuity.connection_generation,&oteryn_protocol_oteryn::ClientCommandValue{command_id,command_type:oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,payload:&payload}).map_err(debug)?;
            write_frame(&mut client,&frame).await?;
            client.shutdown().await?;
            let mut discarded=Vec::new();client.read_to_end(&mut discarded).await?;
            Ok::<_,Box<dyn std::error::Error>>(payload)
        };
        let (end,payload)=tokio::time::timeout(std::time::Duration::from_secs(30),super::fixture::join_two(serving,driving)).await?;
        let payload=payload?;
        let ConnectionEnd::AdmittedThenDisconnected(lost)=end else{return Err(format!("lost dispenser acknowledgement ended with {end:?}").into())};
        let reference=CommandRef::new(lost.game_session_id,CommandId::new(command_id).map_err(debug)?);
        let receipts:i64=sqlx::query_scalar("SELECT count(*) FROM game_item_consume_transform_records WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2 AND recipe='oteryn:dispenser.fill'").bind(lost.game_session_id.as_bytes().as_slice()).bind(i64::try_from(command_id)?).fetch_one(&h.pool).await?;
        assert_eq!(receipts,1);
        let ingress=&owner.states.command_ingress;
        assert!(ingress.pending_reconciliation(reference));
        let (pending,original,receipt)=ingress.pending_use_receipt(lost.game_session_id,lost.item_fence).flatten().ok_or("one outstanding dispenser receipt")?;
        assert_eq!(pending,reference);assert_eq!(original,payload);
        assert!(matches!(receipt,UseReceipt::Dispenser(ref intent) if intent == &payload));
        owner.root.await_ready().await?;
        assert_eq!(owner.lose_control_for_cause(lost,std::time::Duration::ZERO,None).await,crate::gameplay_transport::connection::ControlLossResult::Recorded);
        let (resumed,replay)=super::item_mutation_receipt::resume_replay_command(owner,lost,reference,oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,&payload,last_sequence).await?;
        assert_eq!(resumed.continuity.next_command_id,command_id+1);assert!(!ingress.pending_reconciliation(reference));
        assert_eq!(oteryn_protocol_oteryn::world_object::decode_use_result(&replay).map_err(debug)?,UseDisposition::Committed);
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_item_consume_transform_records WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2 AND recipe='oteryn:dispenser.fill'").bind(resumed.game_session_id.as_bytes().as_slice()).bind(i64::try_from(command_id)?).fetch_one(&h.pool).await?,1);
        assert_eq!(sqlx::query_as::<_,(i64,i16)>("SELECT quantity,lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(72).as_slice()).fetch_one(&h.pool).await?,(0,2));
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(71).as_slice()).fetch_one(&h.pool).await?,2);
        assert_eq!(sqlx::query_scalar::<_,i32>("SELECT charges FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(80).as_slice()).fetch_one(&h.pool).await?,1);
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i236' AND lifecycle=1").fetch_one(&h.pool).await?,2);
        eprintln!("DISPENSER_LOST_ACK_OK");
        return Ok(());
    }
    let command=|id|crate::gameplay_transport::connection::UseCommand{game_session_id:admitted.game_session_id,command_id:id,item_fence:admitted.item_fence};
    let actor=admitted.runtime_actor.ok_or("House actor")?;
    let feet = {
        let runtime = owner.runtime.lock().await;
        let position = runtime.house_actor_state(actor, admitted.game_session_id).map_err(debug)?.position;
        [position.x, position.y, i32::from(position.floor)].map(i32::to_be_bytes).concat()
    };
    assert_ne!(feet, position, "the dispenser is beside the actor");
    let first=owner.use_dispenser_action(actor,command(6),intent.clone(),Some(ItemKey::Instance(id(71))),Some(ItemKey::Instance(id(80)))).await.map_err(|_|"House first use unknown")?.ok_or("House dispenser production route")?;
    assert_eq!(first.disposition,UseDisposition::Committed);
    assert_eq!(sqlx::query_scalar::<_,i32>("SELECT charges FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(80).as_slice()).fetch_one(&h.pool).await?,1);
    // Crystal cask_and_kegs.lua:47-53: a full backpack drops the potions at the actor.
    let backpack = id(70);
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    sqlx::query("WITH bag AS (
          SELECT b.* FROM game_item_container_slots b WHERE b.item_instance_id=encode($1,'hex')::uuid
        ), added AS (
          INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
          SELECT game_character_uuid_v7(),bag.world_id,'Item','oteryn:item.tibia.i3031','definition-r1',1,1,game_character_uuid_v7()
          FROM bag,generate_series(1,20-(SELECT count(*) FROM game_item_container_entries e WHERE e.parent_item_instance_id=bag.item_instance_id))
          RETURNING item_instance_id
        )
        INSERT INTO game_item_container_entries(character_id,world_id,parent_item_instance_id,item_instance_id,placement_ordinal,placed_transaction_id)
        SELECT bag.character_id,bag.world_id,bag.item_instance_id,added.item_instance_id,100+row_number() OVER (ORDER BY added.item_instance_id),game_character_uuid_v7()
        FROM bag,added")
        .bind(backpack.as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_item_container_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid")
        .bind(backpack.as_slice()).fetch_one(&h.pool).await?,20);
    let actor=admitted.runtime_actor.ok_or("House actor")?;
    let last=owner.use_dispenser_action(actor,command(7),intent.clone(),Some(ItemKey::Instance(id(72))),Some(ItemKey::Instance(id(80)))).await.map_err(|_|"House last use unknown")?.ok_or("House exhaustion route")?;
    assert_eq!(last.disposition,UseDisposition::Committed);
    let placement: (i64, String, Vec<u8>, Vec<u8>) = sqlx::query_as("SELECT i.quantity,h.house_key,h.spatial_position,uuid_send(p.reclaim_subject_character_id)
        FROM game_item_instances i JOIN game_item_house_interior_locations h USING(item_instance_id)
        JOIN game_item_house_reclaim_provenance p USING(item_instance_id)
        WHERE i.definition_production_key='oteryn:item.tibia.i236' AND i.lifecycle=1")
        .fetch_one(&h.pool).await?;
    assert_eq!(placement, (1, HOUSE.into(), feet.clone(), id(41).to_vec()));
    let item:(i64,i16)=sqlx::query_as("SELECT quantity,lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(80).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(item,(0,2));
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT (SELECT count(*) FROM game_item_house_interior_locations WHERE item_instance_id=encode($1,'hex')::uuid)+(SELECT count(*) FROM game_item_house_reclaim_provenance WHERE item_instance_id=encode($1,'hex')::uuid)").bind(id(80).as_slice()).fetch_one(&h.pool).await?,0);
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i236' AND lifecycle=1").fetch_one(&h.pool).await?,3);
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(72).as_slice()).fetch_one(&h.pool).await?,1);
    for number in [6,7] {
        let replay=owner.use_dispenser_action(actor,command(number),intent.clone(),None,None).await.map_err(|_|"House replay unknown")?.ok_or("House replay receipt")?;
        assert_eq!(replay.disposition,UseDisposition::Committed);
    }
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_item_consume_transform_records WHERE recipe='oteryn:dispenser.fill'").fetch_one(&h.pool).await?,2);
    move_house_overflow(owner, h, admitted, feet, position).await
}

/// The overflow stays an ordinary House item: its owner can move it on the floor.
async fn move_house_overflow(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    feet: Vec<u8>,
    destination: Vec<u8>,
) -> TestResult {
    use crate::durability::house_interior::{HouseItemAction, HouseItemOutcome, HouseItemRequest};
    let fence = admitted.item_fence.ok_or("House inventory fence")?;
    let (item, placement): (Vec<u8>, Vec<u8>) = sqlx::query_as(
        "SELECT uuid_send(i.item_instance_id),uuid_send(h.placed_transaction_id)
         FROM game_item_instances i JOIN game_item_house_interior_locations h USING(item_instance_id)
         WHERE i.definition_production_key='oteryn:item.tibia.i236' AND h.spatial_position=$1",
    )
    .bind(feet)
    .fetch_one(&h.pool)
    .await?;
    let item = <[u8; 16]>::try_from(item.as_slice())?;
    let request = HouseItemRequest {
        command: crate::foundation::CommandRef::new(
            fence.game_session_id,
            crate::foundation::CommandId::new(902).map_err(debug)?,
        ),
        house: HouseId::new(admitted.world_id, HOUSE).ok_or("House")?,
        item_instance_id: item,
        action: HouseItemAction::TileMove {
            placement: placement.as_slice().try_into()?,
            provenance_revision: 1,
            position: destination.clone(),
        },
        expected_acl_revision: 1,
        expected_guild_revisions: None,
        backpack: None,
        content_revision: "content-1".into(),
        ruleset_revision: "ruleset-1".into(),
        sim_revision: "sim-1".into(),
    };
    let frozen = owner.root.freeze_house_item(owner.character, owner.holder, fence, request).await.map_err(debug)?;
    assert!(matches!(
        owner.root.commit_house_item(owner.character, owner.holder, fence, &frozen).await.map_err(debug)?,
        HouseItemOutcome::Committed(_)
    ));
    let stored: Vec<u8> = sqlx::query_scalar(
        "SELECT spatial_position FROM game_item_house_interior_locations WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(item.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(stored, destination);
    Ok(())
}

async fn house_keg_custody(owner:&ComposedFreshAdmission<'_, '_, '_>,h:&Harness,admitted:AdmittedSession,position:Vec<u8>)->TestResult {
    use crate::durability::house_interior::{HouseItemRequest,HouseItemAction,HouseCharacterSource,HouseItemOutcome,HouseBackpackFacts};
    let fence=admitted.item_fence.ok_or("House inventory fence")?;
    let before:serde_json::Value=sqlx::query_scalar("SELECT to_jsonb(t) FROM game_item_timed_states t WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(73).as_slice()).fetch_one(&h.pool).await?;
    let ordinal:String=sqlx::query_scalar("SELECT placement_ordinal::text FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(73).as_slice()).fetch_one(&h.pool).await?;
    let mut request=HouseItemRequest{
        command:crate::foundation::CommandRef::new(fence.game_session_id,crate::foundation::CommandId::new(900).map_err(debug)?),
        house:HouseId::new(admitted.world_id,HOUSE).ok_or("House")?,item_instance_id:id(73),
        action:HouseItemAction::Place{source:HouseCharacterSource::Inventory{parent:id(70),ordinal:ordinal.parse()?},position},
        expected_acl_revision:1,expected_guild_revisions:None,backpack:None,
        content_revision:"content-1".into(),ruleset_revision:"ruleset-1".into(),sim_revision:"sim-1".into()};
    let place=owner.root.freeze_house_item(owner.character,owner.holder,fence,request.clone()).await.map_err(debug)?;
    let receipt=match owner.root.commit_house_item(owner.character,owner.holder,fence,&place).await.map_err(debug)? {
        HouseItemOutcome::Committed(receipt)=>receipt,other=>return Err(format!("fresh House placement: {other:?}").into())};
    assert_eq!(sqlx::query_scalar::<_,serde_json::Value>("SELECT to_jsonb(t) FROM game_item_timed_states t WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(73).as_slice()).fetch_one(&h.pool).await?,before);
    assert!(matches!(owner.root.commit_house_item(owner.character,owner.holder,fence,&place).await.map_err(debug)?,HouseItemOutcome::AlreadyCommitted(_)));
    request.command=crate::foundation::CommandRef::new(fence.game_session_id,crate::foundation::CommandId::new(901).map_err(debug)?);
    request.action=HouseItemAction::Take{placement:receipt.transaction_id,provenance_revision:1};
    request.backpack=Some(HouseBackpackFacts{definition:crate::durability::item_mint::TypedDefinitionRef{family:"Item".into(),production_key:"oteryn:item.tibia.i2854".into(),revision_ref:"definition-r1".into()},capacity:20});
    let take=owner.root.freeze_house_item(owner.character,owner.holder,fence,request).await.map_err(debug)?;
    assert!(matches!(owner.root.commit_house_item(owner.character,owner.holder,fence,&take).await.map_err(debug)?,HouseItemOutcome::Committed(_)));
    assert!(matches!(owner.root.commit_house_item(owner.character,owner.holder,fence,&take).await.map_err(debug)?,HouseItemOutcome::AlreadyCommitted(_)));
    assert_eq!(sqlx::query_scalar::<_,serde_json::Value>("SELECT to_jsonb(t) FROM game_item_timed_states t WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(73).as_slice()).fetch_one(&h.pool).await?,before);
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_item_timed_state_writes WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(73).as_slice()).fetch_one(&h.pool).await?,0);
    eprintln!("SRX1_PG House keg placement/take/replay preserves 498 charges");
    Ok(())
}

#[path = "house_wrap/charged_wrap.rs"]
mod charged_wrap;

#[test]
fn dispenser_lost_ack_recovers_on_real_resume() -> super::TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("dispenser-lost-ack".into())
        .stack_size(64 << 20)
        .spawn(|| {
            dispenser_lost_ack_scenario().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "dispenser lost-ack scenario panicked")?
        .map_err(Into::into)
}
