use super::recovery_locator_postgres::{assert_row, bind_assignment, run, uuid};
use super::recovery_locator_reconnect::{platform, token};
use crate::bestiary_postgres_harness::{self as fixture, Harness, TestResult, debug, id};
use crate::durability::activity_handoff::{
    ActivityContentPin, ActivityEnterOutcome, ActivityEnterRequest, ActivityHandoffOwner,
    ActivityParticipant, ActivityReturnOutcome, ActivityReturnReason, ActivityReturnRequest,
};
use crate::durability::admission_authority_guards::AdmissionGuardStore;
use crate::durability::character_last_position::{
    LastPositionCell, LastPositionRecord, LastVitals,
};
use crate::durability::fresh_admission::{ExpiredLossReleaseV1, FreshAdmissionStore};
use crate::durability::house_scope_handoff::{
    HouseId, HouseScopeAssignmentCommand, HouseScopeAssignmentOutcome, HouseScopeAssignmentRequest,
};
use crate::durability::house_transfer::{HouseTransferOutcome, HouseEntranceDoor, HouseTransferRequest};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::recovery_evidence_composition::RecoveryEvidenceSubject;
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
};
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityGuardStateV1, AdmissionAuthorityPublicationV1,
};
use crate::foundation::fnd04_verifier::{
    VerifiedRecoveryDurabilityFactsV2, fresh_grant_signing_key_id,
};
use crate::foundation::{
    AuthenticatedTransportRefV1, ChannelId, CharacterId, GameSessionId, RuntimeScopeRefV1,
};
use oteryn_gameplay_dispatch::gameplay_transport::{
    FreshEvidenceSource, composed_test_owner::fresh_fixture::fresh::Source,
};
use oteryn_protocol_oteryn::house_transfer::{CAPABILITY_HOUSE_TRANSFER_V1, HouseTransferAck};
use std::sync::Arc;

const HOUSE_KEY: &str = "oteryn:content.house.locator_test";

async fn verified(
    h: &Harness,
    evidence: &FreshEvidenceSource,
) -> TestResult<(String, RecoveryEvidenceSubject)> {
    let account = uuid(40);
    let credential = token(true, false)?;
    let kid = fresh_grant_signing_key_id(&credential).ok_or("recovery key")?;
    evidence
        .refresh_recovery(&h.root, &h.node, &account, &kid)
        .await
        .map_err(debug)?;
    Ok((
        credential,
        RecoveryEvidenceSubject::new(account, kid).map_err(debug)?,
    ))
}

async fn fence(h: &Harness, session: GameSessionId) -> TestResult<CurrentCharacterItemFence> {
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session)
        .await?
        .0;
    Ok(CurrentCharacterItemFence {
        character_id: crate::domain::CharacterId::from_bytes(
            *current.commit().character_id().as_bytes(),
        )
        .map_err(debug)?,
        game_session_id: session,
        connection_generation: current.current_connection_generation(),
        character_lease_generation: current.current_character_lease().generation(),
        runtime_scope: current.current_runtime_scope(),
        scope_ownership_generation: current.current_scope_generation(),
    })
}

fn session(tag: u8) -> TestResult<GameSessionId> {
    Ok(GameSessionId::decode(&id(tag)).map_err(debug)?)
}

fn transport(tag: u8) -> TestResult<AuthenticatedTransportRefV1> {
    Ok(AuthenticatedTransportRefV1::decode(&[tag; 16]).map_err(debug)?)
}

fn position(scope: RuntimeScopeRefV1) -> LastPositionRecord {
    LastPositionRecord {
        world_id: scope.world_id(),
        cell: LastPositionCell {
            x: 100,
            y: 101,
            floor: 7,
        },
        coordinate_frame_digest: [0x11; 32],
        map_revision_digest: [0x22; 32],
        server_artifact_digest: [0x33; 32],
        vitals: LastVitals::new(83, 17),
        rest: None,
    }
}

async fn fresh_for_transfer(h: &Harness) -> TestResult {
    let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(&h.pool)
        .await?;
    let mut source = Source::new(now)?;
    let mut runtime = Source::new(now)?;
    runtime
        .rows
        .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    h.root
        .publish_runtime_readiness(
            &h.node,
            &AdmissionAuthorityPublicationV1::prepare(&runtime, now).map_err(debug)?,
        )
        .await
        .map_err(debug)?;
    for row in &mut source.rows {
        if matches!(
            row.key,
            AdmissionAuthorityGuardKeyV1::Account { .. }
                | AdmissionAuthorityGuardKeyV1::Character(_)
        ) {
            row.source.authority =
                crate::durability::fresh_admission_composition::COMPOSITION_SOURCE_AUTHORITY.into();
            if let AdmissionAuthorityGuardStateV1::Account { security, .. } = &mut row.state {
                security.provenance.source_authority = "platform-test".into();
            }
        }
    }
    let request = source.request()?;
    source
        .rows
        .retain(|row| !matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    AdmissionGuardStore::from_root(h.root.clone())
        .publish(&AdmissionAuthorityPublicationV1::prepare(&source, now).map_err(debug)?)
        .await
        .map_err(debug)?;
    let result = FreshAdmissionStore::from_root(h.root.clone())
        .commit(&request)
        .await?;
    assert!(matches!(result, crate::foundation::fresh_admission_durability::FreshAdmissionDurableOutcomeV1::Committed(_)), "{result:?}");
    Ok(())
}

async fn setup_house(h: &Harness) -> TestResult<HouseId> {
    let world = fixture::scope()?.world_id();
    let house = HouseId::new(world, HOUSE_KEY).ok_or("House fixture")?;
    sqlx::query(include_str!("../owned_house_fixture.sql"))
        .bind(id(42).as_slice())
        .bind(HOUSE_KEY)
        .bind(id(41).as_slice())
        .execute(&h.pool)
        .await?;
    let tile: Vec<u8> = [200_i32, 201, 7]
        .into_iter()
        .flat_map(i32::to_be_bytes)
        .collect();
    sqlx::query("INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3)")
        .bind(id(42).as_slice())
        .bind(HOUSE_KEY)
        .bind(tile)
        .execute(&h.pool)
        .await?;
    sqlx::query("INSERT INTO game_control_house_scope_grants SELECT session_user,encode($1,'hex')::uuid,$2,op FROM unnest(ARRAY[1,2,3]::SMALLINT[]) op")
        .bind(id(42).as_slice()).bind(HOUSE_KEY).execute(&h.pool).await?;
    let assignment = h
        .root
        .assign_house_scope(HouseScopeAssignmentRequest {
            operation_key: OperationKey::from_bytes([87; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            actor_role: "oteryn_test_admin".into(),
            command: HouseScopeAssignmentCommand::Assign {
                house: house.clone(),
                target: h.node.fact(),
            },
        })
        .await
        .map_err(debug)?;
    assert!(matches!(
        assignment,
        HouseScopeAssignmentOutcome::Committed(_)
    ));
    Ok(house)
}

async fn house_transfer(
    h: &Harness,
    house: &HouseId,
    source: u8,
    destination: u8,
    exit: bool,
) -> TestResult<HouseTransferAck> {
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let scope = fixture::scope()?;
    let origin = scope.channel_id().ok_or("origin Channel")?;
    let fence = fence(h, session(source)?).await?;
    match h
        .root
        .commit_house_transfer(
            &authority,
            &h.node,
            HouseTransferRequest {
                fence,
                transport: transport(9)?,
                command: u64::from(destination),
                house: house.clone(),
                origin,
                ack: HouseTransferAck {
                    transfer: id(destination + 10),
                    session: id(destination),
                    world: *scope.world_id().as_bytes(),
                    channel: *origin.as_bytes(),
                    house: (!exit).then_some(HOUSE_KEY.into()),
                    scope_generation: 1,
                    connection_generation: 1,
                    lease_generation: fence.character_lease_generation + 1,
                    selection: vec![CAPABILITY_HOUSE_TRANSFER_V1],
                    position: if exit { [100, 101, 7] } else { [200, 201, 7] },
                },
                last_position: position(scope),
            },
            (!exit).then_some(HouseEntranceDoor::RequiresAcl(-7)),
            Arc::new(|_, _, _| true),
        )
        .await?
    {
        HouseTransferOutcome::Committed(ack, _) => Ok(ack),
        HouseTransferOutcome::Failed(error) => Err(error.into()),
        HouseTransferOutcome::Refused(reason) => {
            Err(format!("House fixture refused: {reason:?}").into())
        }
    }
}

async fn enter_house(
    h: &Harness,
) -> TestResult<(HouseId, FreshEvidenceSource, tokio::task::JoinHandle<()>)> {
    bind_assignment(h).await?;
    fresh_for_transfer(h).await?;
    let (evidence, peer) = platform(h, 2).await?;
    evidence
        .refresh_account(&h.root, &h.node, &uuid(40))
        .await
        .map_err(debug)?;
    let house = setup_house(h).await?;
    house_transfer(h, &house, 50, 61, false)
        .await
        .map_err(|e| format!("House entry: {e}"))?;
    Ok((house, evidence, peer))
}

#[test]
fn recovery_locator_house_entry_commits_origin_placement() -> TestResult {
    run("locator_house_entry", async |h| {
        let (_, _, peer) = enter_house(h).await?;
        peer.abort();
        assert_row(h, Some((true, 2))).await
    })
}

#[test]
fn recovery_locator_house_exit_commits_channel_placement() -> TestResult {
    run("locator_house_exit", async |h| {
        let (house, _, peer) = enter_house(h).await?;
        let before: i64 =
            sqlx::query_scalar("SELECT locator_revision FROM game_recovery_locator_outbox")
                .fetch_one(&h.pool)
                .await?;
        house_transfer(h, &house, 61, 62, true)
            .await
            .map_err(|e| format!("House exit: {e}"))?;
        peer.abort();
        assert_row(h, Some((true, before + 1))).await
    })
}

#[test]
fn recovery_locator_house_release_reports_absence_on_origin_channel() -> TestResult {
    run("locator_house_release", async |h| {
        let (_, _, peer) = enter_house(h).await?;
        let store =
            FreshAdmissionStore::from_root(h.root.clone()).with_house_lifecycle_owner(&h.node);
        let released = store
            .release_logout_session(session(61)?, &uuid(40), transport(9)?)
            .await?;
        assert!(matches!(released, ExpiredLossReleaseV1::Released { .. }));
        peer.abort();
        let absent: bool =
            sqlx::query_scalar("SELECT NOT present FROM game_recovery_locator_outbox")
                .fetch_one(&h.pool)
                .await?;
        assert!(absent, "House release must supersede the present locator");
        assert_row(h, Some((false, 3))).await
    })
}

#[test]
fn recovery_locator_house_inactivity_eviction_stages_tombstone() -> TestResult {
    run("locator_house_inactivity", async |h| rent_eviction(h, true).await)
}

#[test]
fn recovery_locator_house_rent_default_stages_tombstone() -> TestResult {
    run("locator_house_rent_default", async |h| rent_eviction(h, false).await)
}

async fn rent_eviction(h: &Harness, inactivity: bool) -> TestResult {
    let (_, _, peer) = enter_house(h).await?;
    peer.abort();
    assert_row(h, Some((true, 2))).await?;
    evict_house(h, inactivity).await?;
    assert_row(h, Some((false, 3))).await
}

async fn evict_house(h: &Harness, inactivity: bool) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    if inactivity {
        sqlx::query("UPDATE game_house_rent_config SET rent_period='never', lose_after_inactivity_days=30")
            .execute(&mut *tx).await?;
        sqlx::query("UPDATE game_durability_reconnect_sessions
                     SET training_created_at_us = (extract(epoch FROM clock_timestamp() - interval '31 days') * 1000000)::bigint")
            .execute(&mut *tx).await?;
    } else {
        sqlx::query("UPDATE game_house_rent_config SET rent_period='daily', lose_after_inactivity_days=0")
            .execute(&mut *tx).await?;
        sqlx::query("UPDATE game_house_properties SET rent_gold=100, paid_until=clock_timestamp()-interval '1 day'")
            .execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_house_rent_state(world_id,house_key,next_rent_at,warnings,grace_until,grace_ownership_generation)
                     SELECT world_id, house_key, paid_until, 7, paid_until, ownership_generation FROM game_house_properties WHERE house_key=$1")
            .bind(HOUSE_KEY).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
    assert!(h.root.advance_house_rent(&authority, &h.node, fixture::scope()?, 1).await?);
    assert_eq!(sqlx::query_scalar::<_, i16>(
        "SELECT session_state FROM game_durability_reconnect_sessions WHERE game_session_id=$1::uuid"
    ).bind(uuid(61)).fetch_one(&h.pool).await?, 3);
    Ok(())
}

#[test]
fn g1loc_pg_upgrade_tombstones_legacy_house_logout() -> TestResult {
    run("locator_legacy_logout", async |h| {
        legacy_house_terminal(h, false).await
    })
}

#[test]
fn g1loc_pg_upgrade_tombstones_legacy_house_eviction() -> TestResult {
    run("locator_legacy_eviction", async |h| {
        legacy_house_terminal(h, true).await
    })
}

async fn restore_3701_locator_writer(h: &Harness) -> TestResult {
    // Restore the exact 3701 locator schema and writer before committing
    // placement and terminal transitions. The fixture has no outbox rows yet.
    let migrator = &oteryn_gameplay_durability::GAME_MIGRATOR;
    let legacy = migrator.iter().find(|m| m.version == 3701).ok_or("3701 migration")?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SELECT game_drop_recovery_locator_outbox()")
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM _sqlx_migrations WHERE version = 3704")
        .execute(&mut *tx)
        .await?;
    sqlx::migrate::Migrate::apply(&mut *tx, "_sqlx_migrations", legacy).await?;
    tx.commit().await?;
    Ok(())
}

async fn legacy_house_terminal(h: &Harness, eviction: bool) -> TestResult {
    restore_3701_locator_writer(h).await?;
    let (_, _, peer) = enter_house(h).await?;
    peer.abort();
    if eviction {
        evict_house(h, false).await?;
    } else {
        let store =
            FreshAdmissionStore::from_root(h.root.clone()).with_house_lifecycle_owner(&h.node);
        let released = store
            .release_logout_session(session(61)?, &uuid(40), transport(9)?)
            .await?;
        assert!(matches!(released, ExpiredLossReleaseV1::Released { .. }));
    }
    assert_row(h, Some((true, 1))).await?;

    oteryn_gameplay_durability::GAME_MIGRATOR.run(&h.pool).await?;
    super::recovery_locator_reporter::assert_upgrade_tombstone(h).await
}

#[test]
fn recovery_locator_upgrade_tombstones_old_channel_after_fresh_admission() -> TestResult {
    run("locator_legacy_reentry", async |h| {
        restore_3701_locator_writer(h).await?;
        let (_, _, peer) = enter_house(h).await?;
        peer.abort();
        let released = FreshAdmissionStore::from_root(h.root.clone())
            .with_house_lifecycle_owner(&h.node)
            .release_logout_session(session(61)?, &uuid(40), transport(9)?)
            .await?;
        assert!(matches!(released, ExpiredLossReleaseV1::Released { .. }));
        assert_row(h, Some((true, 1))).await?;

        // Seed the outdoor position left by an offline relocation. A saved
        // House position would exercise the independent Channel-switch lock.
        let relocated = sqlx::query(
            "UPDATE game_character_last_positions
             SET tile_x = origin_tile_x, tile_y = origin_tile_y, tile_floor = origin_tile_floor,
                 write_sequence = write_sequence + 1,
                 house_key = NULL, origin_channel_id = NULL,
                 origin_tile_x = NULL, origin_tile_y = NULL, origin_tile_floor = NULL
             WHERE character_id = $1::uuid AND house_key = $2",
        )
        .bind(uuid(fixture::CHARACTER))
        .bind(HOUSE_KEY)
        .execute(&h.pool)
        .await?;
        assert_eq!(relocated.rows_affected(), 1);
        fresh_on_unbound_channel(h).await?;
        assert_row(h, Some((true, 1))).await?;

        oteryn_gameplay_durability::GAME_MIGRATOR
            .run(&h.pool)
            .await?;
        super::recovery_locator_reporter::assert_upgrade_tombstone(h).await
    })
}

async fn fresh_on_unbound_channel(h: &Harness) -> TestResult {
    let node = fixture::register(&h.root, 3).await?;
    let channel = ChannelId::decode(&id(44)).map_err(debug)?;
    let world = fixture::scope()?.world_id();
    let scope = RuntimeScopeRefV1::channel(world, channel);
    sqlx::query(
        "INSERT INTO game_control_scope_grants (control_role, world_id, channel_id, operation)
         VALUES (session_user, $1::uuid, $2::uuid, 1)",
    )
    .bind(uuid(fixture::WORLD))
    .bind(uuid(44))
    .execute(&h.pool)
    .await?;
    let result = h
        .writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([44; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Assign {
                scope,
                target: node.fact(),
            },
        })
        .await
        .map_err(debug)?;
    let AssignmentOutcome::Committed(receipt) = result else {
        return Err(format!("second Channel assignment: {result:?}").into());
    };
    assert_eq!(receipt.assignment.ownership_generation, 1);

    let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(&h.pool)
        .await?;
    let mut runtime = Source::new(now)?;
    runtime
        .rows
        .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    runtime.rows[0].key = AdmissionAuthorityGuardKeyV1::Runtime(scope);
    h.root
        .publish_runtime_readiness(
            &node,
            &AdmissionAuthorityPublicationV1::prepare(&runtime, now).map_err(debug)?,
        )
        .await
        .map_err(debug)?;

    let mut source = Source::new(now)?;
    source.current.channel_id = channel;
    let keys = source
        .rows
        .iter()
        .map(|row| {
            if matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)) {
                AdmissionAuthorityGuardKeyV1::Runtime(scope)
            } else {
                row.key.clone()
            }
        })
        .collect::<Vec<_>>();
    source.rows = AdmissionGuardStore::from_root(h.root.clone())
        .load(&keys)
        .await?
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or("missing second admission guards")?;
    let AdmissionAuthorityGuardStateV1::Character {
        lease_generation,
        holder: None,
        ..
    } = &source.rows[1].state
    else {
        return Err("House logout did not release the Character guard".into());
    };
    source.current.character_lease_generation = *lease_generation;
    let candidate = session(62)?;
    let request =
        source.request_with_nonce(candidate, transport(10)?, None, now, Some([62; 32]))?;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let result = store.commit(&request).await?;
    assert!(matches!(result, crate::foundation::fresh_admission_durability::FreshAdmissionDurableOutcomeV1::Committed(_)), "second Channel admission: {result:?}");
    assert_eq!(
        store
            .current_session_at(candidate)
            .await?
            .0
            .current_runtime_scope(),
        scope
    );
    Ok(())
}

#[test]
fn recovery_locator_upgrade_keeps_present_for_live_house_origin() -> TestResult {
    run("locator_legacy_house_present", async |h| {
        restore_3701_locator_writer(h).await?;
        let (_, _, peer) = enter_house(h).await?;
        peer.abort();
        oteryn_gameplay_durability::GAME_MIGRATOR
            .run(&h.pool)
            .await?;
        assert_row(h, Some((true, 1))).await
    })
}

#[test]
fn recovery_locator_house_exit_resume_advances_the_committed_placement() -> TestResult {
    run("locator_house_resume", async |h| {
        let (house, evidence, peer) = enter_house(h).await?;
        house_transfer(h, &house, 61, 62, true)
            .await
            .map_err(|e| format!("House exit: {e}"))?;
        let before: i64 =
            sqlx::query_scalar("SELECT locator_revision FROM game_recovery_locator_outbox")
                .fetch_one(&h.pool)
                .await?;
        let candidate = h
            .root
            .house_transfer_recovery(session(50)?)
            .await?
            .ok_or("House exit recovery")?;
        assert!(candidate.ack.house.is_none());
        let (credential, subject) = verified(h, &evidence).await?;
        let facts = h
            .root
            .verify_registered_recovery(&h.node, &subject, &credential, &candidate.current)
            .await
            .map_err(debug)?
            .map_err(debug)?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let result = h
            .root
            .recover_house_transfer(
                &authority,
                &h.node,
                candidate,
                facts,
                transport(92)?,
                Arc::new(|_, _, _| true),
            )
            .await?;
        peer.abort();
        assert_eq!(result.ack.connection_generation, 2);
        assert_row(h, Some((true, before + 1))).await
    })
}

async fn allocate_activity(h: &Harness) -> TestResult<(RuntimeScopeRefV1, u64)> {
    let world = fixture::scope()?.world_id();
    let scope = RuntimeScopeRefV1::instance(world, id(88)).map_err(debug)?;
    sqlx::query("INSERT INTO game_control_activity_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,1)")
        .bind(id(42).as_slice()).bind(id(88).as_slice()).execute(&h.pool).await?;
    let result = h
        .writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([88; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Assign {
                scope,
                target: h.node.fact(),
            },
        })
        .await
        .map_err(debug)?;
    let AssignmentOutcome::Committed(receipt) = result else {
        return Err("Activity allocation".into());
    };
    let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(&h.pool)
        .await?;
    let mut source = Source::new(now)?;
    source
        .rows
        .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    source.rows[0].key = AdmissionAuthorityGuardKeyV1::Runtime(scope);
    h.root
        .publish_runtime_readiness(
            &h.node,
            &AdmissionAuthorityPublicationV1::prepare(&source, now).map_err(debug)?,
        )
        .await
        .map_err(debug)?;
    Ok((scope, receipt.assignment.source_revision))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActivityPlacement {
    Entry,
    Return,
    Resume,
}

#[test]
fn recovery_locator_activity_entry_commits_origin_placement() -> TestResult {
    run("locator_activity_entry", async |h| {
        activity(h, ActivityPlacement::Entry).await
    })
}

#[test]
fn recovery_locator_activity_return_commits_channel_placement() -> TestResult {
    run("locator_activity_return", async |h| {
        activity(h, ActivityPlacement::Return).await
    })
}

#[test]
fn recovery_locator_activity_return_resume_advances_the_committed_placement() -> TestResult {
    run("locator_activity_resume", async |h| {
        activity(h, ActivityPlacement::Resume).await
    })
}

async fn activity(h: &Harness, placement: ActivityPlacement) -> TestResult {
    bind_assignment(h).await?;
    fresh_for_transfer(h).await?;
    let (evidence, peer) = platform(h, 2).await?;
    evidence
        .refresh_account(&h.root, &h.node, &uuid(40))
        .await
        .map_err(debug)?;
    let source = fence(h, session(50)?).await?;
    let (destination_scope, source_revision) = allocate_activity(h).await?;
    let position = position(source.runtime_scope);
    let pin = ActivityContentPin {
        coordinate_frame_digest: position.coordinate_frame_digest,
        map_revision_digest: position.map_revision_digest,
        server_artifact_digest: position.server_artifact_digest,
    };
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.server_artifact_digest.as_slice())
            .bind([0x44_u8; 32].as_slice()).bind(pin.coordinate_frame_digest.as_slice()).execute(&h.pool).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let owner = ActivityHandoffOwner::new(h.root.clone());
    let handoff = id(89);
    let entry = owner
        .enter(
            &authority,
            &h.node,
            ActivityEnterRequest {
                handoff_id: handoff,
                command_id: 1,
                initiating_character_id: CharacterId::decode(source.character_id.as_bytes())
                    .map_err(debug)?,
                source_activation_sequence: None,
                activity_key: "oteryn:activity.owner_fixture".into(),
                template_revision: "fixture-template-1".into(),
                content_revision: "content-1".into(),
                destination_scope,
                destination_generation: source.scope_ownership_generation,
                destination_assignment_source_revision: source_revision,
                destination_content: pin,
                time_limit_ms: 60_000,
                participants: vec![ActivityParticipant {
                    source,
                    destination_game_session_id: session(90)?,
                    destination_transport: Some(transport(90)?),
                    selected_capabilities: vec![],
                    source_position: position,
                    source_position_write_sequence: 1,
                    destination_cell: LastPositionCell {
                        x: 200,
                        y: 201,
                        floor: 7,
                    },
                    exit_position: position,
                }],
            },
        )
        .await?;
    assert!(
        matches!(entry, ActivityEnterOutcome::Entered(_)),
        "{entry:?}"
    );
    if placement == ActivityPlacement::Entry {
        peer.abort();
        return assert_row(h, Some((true, 2))).await;
    }
    let entry_revision: i64 =
        sqlx::query_scalar("SELECT locator_revision FROM game_recovery_locator_outbox")
            .fetch_one(&h.pool)
            .await?;
    let returned = owner
        .return_participant(
            &authority,
            &h.node,
            ActivityReturnRequest {
                return_id: id(91),
                handoff_id: handoff,
                command_id: Some(2),
                source: fence(h, session(90)?).await?,
                destination_game_session_id: session(92)?,
                destination_transport: Some(transport(92)?),
                destination_generation: source.scope_ownership_generation,
                reason: ActivityReturnReason::Exit,
                current_vitals: None,
                current_rest: None,
            },
        )
        .await?;
    assert!(
        matches!(returned, ActivityReturnOutcome::Returned(_)),
        "{returned:?}"
    );
    if placement == ActivityPlacement::Return {
        peer.abort();
        return assert_row(h, Some((true, entry_revision + 1))).await;
    }
    let before: i64 =
        sqlx::query_scalar("SELECT locator_revision FROM game_recovery_locator_outbox")
            .fetch_one(&h.pool)
            .await?;
    let candidate = owner
        .transfer_recovery(session(90)?)
        .await?
        .ok_or("Activity return recovery")?;
    let (credential, subject) = verified(h, &evidence).await?;
    let facts: VerifiedRecoveryDurabilityFactsV2 = h
        .root
        .verify_registered_recovery(&h.node, &subject, &credential, &candidate.current)
        .await
        .map_err(debug)?
        .map_err(debug)?;
    let resumed = owner
        .recover_transfer(
            &authority,
            &h.node,
            candidate,
            facts,
            transport(93)?,
            Arc::new(|_, _, _| true),
        )
        .await?;
    peer.abort();
    assert_eq!(resumed.connection_generation, 2);
    assert_row(h, Some((true, before + 1))).await
}
