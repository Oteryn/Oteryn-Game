//! A guest whose name leaves the guest list while they stand in the House is moved out to the
//! entrance on the same connection.
use super::TestResult;
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{
    RecoverySource, TRANSFER_TEST_HOUSE, create_other_house_owner, drive,
    initialize_transfer_source_for_owner, prepare_owned_session, prepare_transfer_scene,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    GameSessionId, GameSessionState, MessageType, MovementLocalPosition, decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ConnectionEnd, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use oteryn_protocol_oteryn::activity_scope::{STATE_DOMAIN_ACTIVITY_SCOPE, decode_activity_scope};
use oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1;
use oteryn_protocol_oteryn::house_transfer::CAPABILITY_HOUSE_TRANSFER_V1;
use oteryn_protocol_oteryn::{CommandStatus, decode_snapshot_chunk};
use std::time::Duration;

#[test]
fn guest_removed_from_the_list_leaves_to_the_entrance_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("house-access-eviction", || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "house_eviction", true, false).await?;
            let result = guest_leaves(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

/// The guest and door rows of the visiting Character, written or taken away as one change.
async fn invite(h: &Harness, invited: bool) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let statement = if invited {
        "INSERT INTO game_house_acl_entries(world_id,house_key,list_key,character_id) SELECT encode($1,'hex')::uuid,$2,entry,encode($3,'hex')::uuid FROM unnest(ARRAY['guest','door:32309:32804:-7']) AS lists(entry)"
    } else {
        "DELETE FROM game_house_acl_entries WHERE world_id=encode($1,'hex')::uuid AND house_key=$2 AND character_id=encode($3,'hex')::uuid"
    };
    let changed = sqlx::query(statement)
        .bind(id(42).as_slice())
        .bind(TRANSFER_TEST_HOUSE)
        .bind(id(41).as_slice())
        .execute(&mut *tx)
        .await?;
    assert_eq!(changed.rows_affected(), 2);
    tx.commit().await?;
    Ok(())
}

async fn guest_leaves(h: &Harness) -> TestResult {
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (controller, cells, deps) = prepare_transfer_scene(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(controller.active().ok_or("active native generation")?);
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    let landlord = create_other_house_owner(h, &authority, &evidence.evidence).await?;
    let mut source = initialize_transfer_source_for_owner(
        h,
        &owner,
        &deps,
        cells.scope().generation_digest,
        landlord,
    )
    .await?;
    drop(owner);
    let mut owner = deps.owner(h, &authority);
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    source.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[CAPABILITY_HOUSE_TRANSFER_V1, CAPABILITY_BOSS_ENCOUNTER_V1],
    )
    .ok_or("House selection")?;
    invite(h, true).await?;
    let (inside, status, _) = drive(&owner, source, false).await?;
    assert_eq!(status, CommandStatus::Accepted);

    // The owner clears the list. `house_wire` covers the mark that the real command sets.
    invite(h, false).await?;
    let scope = inside.item_fence.ok_or("House fence")?.runtime_scope;
    owner.states.house_access.changed(scope);

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = Box::pin(serve_admitted(&mut server, inside, &owner, IDLE_LIVENESS)).await;
        drop(server);
        end
    };
    let observing = async {
        let mut barrier: Option<Vec<u8>> = None;
        let mut arrived = false;
        loop {
            let raw = super::item_look_fixtures::read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&raw).map_err(debug)?;
            if arrived && envelope.message_type() == MessageType::SnapshotCommit {
                break;
            }
            if envelope.message_type() != MessageType::SnapshotChunk {
                continue;
            }
            let (_, domains) = decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
            let scope = domains
                .iter()
                .find(|domain| domain.domain_id == STATE_DOMAIN_ACTIVITY_SCOPE);
            match (&barrier, scope) {
                (None, Some(scope)) => {
                    assert_eq!(domains.len(), 1, "the scope change stands alone");
                    barrier = Some(scope.payload.to_vec());
                }
                (Some(sent), Some(scope)) => {
                    assert_eq!(scope.payload, sent.as_slice());
                    arrived = true;
                }
                (Some(_), None) => return Err("the Channel snapshot lost its scope".into()),
                (None, None) => {}
            }
        }
        // The Channel snapshot is on the wire, so the connection outlived the exit.
        let moved = decode_activity_scope(&barrier.ok_or("scope change")?).map_err(debug)?;
        assert_eq!(moved.source_session, *inside.game_session_id.as_bytes());
        assert!(!moved.requires_ack);
        let session = GameSessionId::decode(&moved.session).map_err(debug)?;
        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?;
        assert_eq!(current.session_state(), GameSessionState::Active);
        drop(client);
        Ok::<_, Box<dyn std::error::Error>>(session)
    };
    let (end, observed) = tokio::time::timeout(Duration::from_secs(20), async {
        tokio::join!(serving, observing)
    })
    .await?;
    let session = observed?;
    let (ConnectionEnd::AdmittedThenDisconnected(outside)
    | ConnectionEnd::AdmittedThenClosed(outside, _)) = end
    else {
        return Err(format!("eviction end: {end:?}").into());
    };
    assert_eq!(outside.game_session_id, session);

    let entrance = crate::gameplay_transport::house_query::entrance(TRANSFER_TEST_HOUSE)
        .ok_or("House entrance")?;
    let entrance = MovementLocalPosition {
        x: entrance.x,
        y: entrance.y,
        floor: entrance.floor,
    };
    {
        let runtime = owner.runtime.lock().await;
        let actor = inside.runtime_actor.ok_or("House actor")?;
        assert!(
            runtime
                .house_actor_state(actor, inside.game_session_id)
                .is_err()
        );
        assert!(
            runtime
                .positioned_actor_census()
                .map_err(debug)?
                .iter()
                .any(|(_, at, held)| *held == Some(session) && at.position() == entrance)
        );
    }
    // The entry tile is free again: an entry that found a resident there answers NoRoom.
    invite(h, true).await?;
    let (_, status, _) = drive(&owner, outside, false).await?;
    assert_eq!(status, CommandStatus::Accepted);
    Ok(())
}
