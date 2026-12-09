use super::{Dependencies, Harness, TestResult, debug, fixture, id, maintain_ready};
use crate::bestiary_postgres_harness::{publish_readiness_for_scope, scope};
use crate::foundation::{ChannelRuntimeV1, CharacterId};
use crate::gameplay_transport::{
    ComposedFreshAdmission, SeamRooms, SecureIdentifiers,
    connection::{
        AdmittedSession, ConnectionEnd, ControlLossResult, FreshAdmissionAuthority, IDLE_LIVENESS,
        admit_frame, serve_admitted,
    },
    tcp_tls::{read_frame, write_frame},
    world_required_capabilities::{BoundRequiredCapabilities, offered_for_scope},
};
use oteryn_protocol_oteryn::{
    ClientBootstrapValue, ClientCommandValue, CommandStatus, MessageType, decode_command_result,
    decode_snapshot_chunk, decode_state_delta, decode_wire_envelope, encode_client_bootstrap,
    encode_client_command, item_view, player_trade as wire,
    recovery::{ClientResumeValue, encode_client_resume},
    world_spatial_entities::EntityRef,
};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

use super::house_transfer_fixtures::{RecoverySource, create_other_house_owner};

const GOLD: &str = "oteryn:item.tibia.i3031";
const FOOD: &str = "oteryn:item.tibia.i3607";
const GOLD_COUNT: u32 = 37;
const FOOD_COUNT: u32 = 3;
const CAPS: &[u32] = &[4, 6, 21, 60];
const DEADLINE: Duration = Duration::from_secs(180);
const CONFIRM: u64 = 2;

#[test]
fn lost_completion_to_both_clients_resumes_either_accepting_side_once() -> TestResult {
    run_cases(
        stringify!(lost_completion_to_both_clients_resumes_either_accepting_side_once),
        &[Case::ResumeFirst, Case::ResumeSecond],
    )
}

#[test]
fn queued_second_accept_cannot_settle_after_recovering_the_first_acceptor() -> TestResult {
    run_cases(
        stringify!(queued_second_accept_cannot_settle_after_recovering_the_first_acceptor),
        &[Case::ReplaceGeneration],
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    ResumeFirst,
    ResumeSecond,
    ReplaceGeneration,
}

fn run_cases(name: &'static str, cases: &'static [Case]) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::antidup::run_case(name, move || {
        for &case in cases {
            fixture::run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "e04_lost_completion", true, false)
                        .await?;
                let outcome = tokio::time::timeout(DEADLINE, Box::pin(scenario(&h, case))).await;
                h.cleanup().await?;
                outcome?
            })?;
        }
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn scenario(h: &Harness, case: Case) -> TestResult {
    let recovering_side_confirms_last = case == Case::ResumeSecond;
    let source = RecoverySource::start(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = {
        let _boot = h.root.boot_pass_deadline(Duration::from_secs(10));
        h.root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?
    };
    let scope = scope()?;
    let world = scope.world_id();
    let channel =
        crate::foundation::ChannelId::decode(&id(crate::bestiary_postgres_harness::CHANNEL))
            .map_err(debug)?;
    publish_readiness_for_scope(&h.pool, &h.root, &h.node, 1, scope).await?;
    let characters = [
        id(41),
        create_other_house_owner(h, &authority, &source.evidence).await?,
    ];
    for (side, (key, count)) in [(GOLD, GOLD_COUNT), (FOOD, FOOD_COUNT)]
        .into_iter()
        .enumerate()
    {
        let seed = 90 + 2 * u8::try_from(side)?;
        super::player_trade_fixtures::seed_trade_backpack(
            &h.pool,
            characters[side],
            seed,
            seed + 1,
            key,
            i64::from(count),
        )
        .await?;
    }
    let (content, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_source(
        world,
        "content-1",
        Some(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        ))),
    )?;
    let active = content.active().ok_or("active trade content")?;
    let index = active
        .native_gameplay()
        .and_then(|native| native.item_index())
        .ok_or("item index")?;
    let definitions = [GOLD, FOOD].map(|key| index.definition_ref("Item", key, "definition-r1"));
    let [Some(gold), Some(food)] = definitions else {
        return Err("trade item definitions missing".into());
    };
    let definitions = [gold.get(), food.get()];
    let frame_digest = pin.frame_binding().digest();
    let room = pin.qualified_room().clone();
    let (pin, _, _, _) = pin.into_channel_parts();
    let mut deps = Dependencies::with_content(
        pin.clone(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let assign_runtime =
        |assignment: &crate::durability::runtime_scope_assignment::RuntimeScopeAssignment,
         node: &crate::durability::runtime_scope_assignment::NodeIncarnationProof,
         content_pin| {
            ChannelRuntimeV1::from_committed_assignment(
                world,
                channel,
                node.fact().node_id(),
                node.fact().registration_revision(),
                assignment.ownership_generation,
                assignment.source_revision,
                &assignment.decision_identity,
                4,
                content_pin,
            )
            .map_err(debug)
        };
    let assignment = h
        .root
        .read_runtime_scope_assignment(scope)
        .await
        .map_err(debug)?
        .ok_or("initial scope assignment")?;
    *deps.runtime.get_mut() = assign_runtime(&assignment, &h.node, pin.clone())?;
    sqlx::query("INSERT INTO game_control_scope_grants SELECT session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,operation FROM unnest(ARRAY[2,4]::smallint[]) operation")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice())
        .bind(active.identity().server_artifact_digest().as_slice())
        .bind(active.identity().client_artifact_digest().as_slice())
        .bind(frame_digest.as_slice()).execute(&h.pool).await?;
    // Native first entry needs the committed daily epoch. Keep admission open
    // until the original sessions and, in the lost-ack case, the replay settle.
    let map = deps.room.movement_cells().scope().map_revision.as_str();
    assert!(sqlx::query_scalar::<_, bool>(
        "SELECT game_world_reset_initialize(encode($1,'hex')::uuid,$2,$3,$2,$4,$5,'TIBIA_SERVER_SAVE_BERLIN_06',1)"
    ).bind(world.as_bytes().as_slice())
        .bind(active.identity().server_artifact_digest().as_slice()).bind(map)
        .bind(active.identity().client_artifact_digest().as_slice()).bind(frame_digest.as_slice())
        .fetch_one(&h.pool).await?);

    let configure = |owner: &mut ComposedFreshAdmission<'_, '_, '_>, generation| -> TestResult {
        owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
            &[],
            scope,
            generation,
            "policy-1",
            offered_for_scope(false, Some(active)),
        )
        .map_err(debug)?;
        Ok(())
    };
    let mut owner = deps.owner(h, &authority);
    configure(&mut owner, 1)?;
    owner.active_generation = Some(active);
    owner.evidence = &source.evidence;
    owner.rooms = SeamRooms::new(Some(&deps.room), Some(&deps.room));
    let (a, server_a, mut client_a) = fresh(&owner, id(40), characters[0], 51, 1).await?;
    let (b, server_b, mut client_b) = fresh(&owner, id(120), characters[1], 52, 1).await?;

    let (first, second) = if recovering_side_confirms_last {
        (1, 0)
    } else {
        (0, 1)
    };
    let mut serving = [
        Box::pin(serve_peer(server_a, a, &owner)),
        Box::pin(serve_peer(server_b, b, &owner)),
    ];
    let mut clients = [&mut client_a, &mut client_b];
    let target = |session: AdmittedSession| -> TestResult<EntityRef> {
        let actor = session.runtime_actor.ok_or("trade actor")?;
        Ok(EntityRef {
            identity: actor.placement_identity(),
            generation: actor.actor_local_generation(),
        })
    };
    let mut handles = [0; 2];
    for side in 0..2 {
        let (_, inventory) = tokio::select! {
            end = &mut serving[side] => return Err(format!("trader ended during snapshot: {end:?}").into()),
            snapshot = snapshot(clients[side]) => snapshot?,
        };
        assert_eq!(
            counts(&inventory, definitions),
            [[GOLD_COUNT, 0], [0, FOOD_COUNT]][side]
        );
        handles[side] = inventory.entries[0].handle.get();
    }
    let mut inventory_before = custody(&h.pool).await?;
    assert_eq!(inventory_before.len(), 2);
    let [mut serve_a, mut serve_b] = serving;
    let payload = tokio::select! {
        end = &mut serve_a => return Err(format!("first trader ended during offers: {end:?}").into()),
        end = &mut serve_b => return Err(format!("second trader ended during offers: {end:?}").into()),
        payload = async {
            for (side, partner) in [target(b)?, target(a)?].into_iter().enumerate() {
                let offer = wire::encode_intent(wire::Intent::Offer { partner, item: handles[side] }).map_err(debug)?;
                send(clients[side], 1, 1, &offer).await?;
                result(clients[side], 1, CommandStatus::Accepted, wire::ResultCode::Offered).await?;
            }
            let trade_id = trade_ready(clients[first]).await?;
            let payload = wire::encode_intent(wire::Intent::Accept { trade_id }).map_err(debug)?;
            send(clients[first], 1, CONFIRM, &payload).await?;
            result(clients[first], CONFIRM, CommandStatus::Accepted, wire::ResultCode::Accepted).await?;
            Ok::<_, Box<dyn std::error::Error>>(payload)
        } => payload?,
    };
    assert_eq!(custody(&h.pool).await?, inventory_before);

    if case == Case::ReplaceGeneration {
        // Queue the final accept on its original transport, then suspend that
        // connection until the first acceptor has a newly committed generation.
        send(clients[1], 1, CONFIRM, &payload).await?;
        clients[0].shutdown().await?;
        let ConnectionEnd::AdmittedThenDisconnected(lost) = serve_a.await else {
            return Err("first acceptor did not disconnect".into());
        };
        assert_eq!(
            owner.lose_control(lost, Duration::ZERO, None).await,
            ControlLossResult::Recorded,
        );
        let (resumed, mut server, mut client) = admit_replacement(&owner, lost).await?;
        let mut replacement = Box::pin(serve_admitted(&mut server, resumed, &owner, IDLE_LIVENESS));
        let (generation, inventory) = tokio::select! {
            end = &mut replacement => return Err(format!("replacement ended during snapshot: {end:?}").into()),
            snapshot = snapshot(&mut client) => snapshot?,
        };
        assert_eq!(generation, lost.continuity.connection_generation + 1);
        assert_eq!(counts(&inventory, definitions), [GOLD_COUNT, 0]);
        tokio::select! {
            end = &mut serve_b => return Err(format!("queued accept ended with {end:?}").into()),
            checked = result(clients[1], CONFIRM, CommandStatus::Accepted, wire::ResultCode::Stale) => checked?,
        }
        assert_eq!(custody(&h.pool).await?, inventory_before);
        assert_eq!(trade_counts(&h.pool).await?, (0, 0, 0));
        return Ok(());
    }

    // Suspend before COMMIT with a real database lock so the ACK stall arms
    // exactly the second accept, after all inventory mutations are staged.
    let mut lock = h.pool.begin().await?;
    sqlx::query("LOCK TABLE game_item_audit_outbox IN SHARE MODE")
        .execute(&mut *lock)
        .await?;
    let blocker = sqlx::query_scalar::<_, i32>("SELECT pg_backend_pid()")
        .fetch_one(&mut *lock)
        .await?;
    let mut serving = [serve_a, serve_b];
    send(clients[second], 1, CONFIRM, &payload).await?;
    tokio::select! {
        end = &mut serving[second] => return Err(format!("accept ended before commit: {end:?}").into()),
        writer = blocked_writer(&h.pool, blocker) => { writer?; }
    }
    assert_eq!(custody(&h.pool).await?, inventory_before);
    let (end, stalled) = {
        let committing = crate::durability::with_stalled_commit_response(&mut serving[second]);
        tokio::pin!(committing);
        let committed = async {
            lock.rollback().await?;
            loop {
                if trade_counts(&h.pool).await? == (1, 2, 1) {
                    return Ok::<_, Box<dyn std::error::Error>>(());
                }
                tokio::task::yield_now().await;
            }
        };
        tokio::select! {
            end = &mut committing => return Err(format!("accept escaped stalled commit: {end:?}").into()),
            outcome = committed => outcome?,
        }
        // The non-confirming transport has not been polled since the first accept.
        // Cut both before either can read its completion.
        for client in &mut clients {
            client.shutdown().await?;
        }
        committing.await
    };
    assert!(stalled);
    let ConnectionEnd::AdmittedThenDisconnected(confirming) = end else {
        return Err(format!("confirming transport ended with {end:?}").into());
    };
    let ConnectionEnd::AdmittedThenDisconnected(waiting) = (&mut serving[first]).await else {
        return Err("waiting transport failed to hand back its session".into());
    };
    drop(serving);
    for client in clients {
        no_completion(client).await?;
    }
    let (left, right) = inventory_before.split_at_mut(1);
    std::mem::swap(&mut left[0].1, &mut right[0].1);
    assert_eq!(custody(&h.pool).await?, inventory_before);
    let sessions = if recovering_side_confirms_last {
        [confirming, waiting]
    } else {
        [waiting, confirming]
    };
    maintain_ready(&h.root).await?;
    for session in sessions {
        assert_eq!(
            owner.lose_control(session, Duration::ZERO, None).await,
            ControlLossResult::Recorded
        );
    }
    let outcome = if recovering_side_confirms_last {
        wire::ResultCode::Completed
    } else {
        wire::ResultCode::Accepted
    };
    resume(&owner, sessions[0], &payload, definitions, outcome).await?;
    assert_eq!(custody(&h.pool).await?, inventory_before);
    assert_eq!(trade_counts(&h.pool).await?, (1, 2, 1));
    Ok(())
}

async fn serve_peer(
    mut server: DuplexStream,
    session: AdmittedSession,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> ConnectionEnd {
    serve_admitted(&mut server, session, owner, IDLE_LIVENESS).await
}

async fn custody(pool: &sqlx::PgPool) -> TestResult<Vec<(Vec<u8>, Vec<u8>, i64)>> {
    Ok(sqlx::query_as(
        "SELECT uuid_send(e.item_instance_id), uuid_send(e.character_id), i.quantity
         FROM game_item_container_entries e JOIN game_item_instances i USING (item_instance_id)
         WHERE e.item_instance_id IN (encode($1,'hex')::uuid, encode($2,'hex')::uuid)
         ORDER BY e.item_instance_id",
    )
    .bind(id(91).as_slice())
    .bind(id(93).as_slice())
    .fetch_all(pool)
    .await?)
}

async fn trade_counts(pool: &sqlx::PgPool) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_player_trades),
                (SELECT count(*) FROM game_player_trade_receipts),
                (SELECT count(*) FROM game_item_audit_outbox a JOIN game_player_trades t ON t.event_id=a.event_id)"
    ).fetch_one(pool).await?)
}

async fn no_completion(client: &mut DuplexStream) -> TestResult {
    loop {
        let bytes = match read_frame(client).await {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        let frame = decode_wire_envelope(&bytes).map_err(debug)?;
        if frame.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(frame.payload()).map_err(debug)?;
            assert_ne!(reply.payload, wire::ResultCode::Completed.payload());
        }
        if frame.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(frame.payload()).map_err(debug)?;
            if delta.domain_id == wire::STATE_DOMAIN_PLAYER_TRADE {
                assert_ne!(wire::decode_state(delta.payload).map_err(debug)?.reason, 1);
            }
        }
    }
}
async fn fresh(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    account: [u8; 16],
    character: [u8; 16],
    nonce: u8,
    generation: u64,
) -> TestResult<(AdmittedSession, DuplexStream, DuplexStream)> {
    maintain_ready(owner.root).await?;
    let token = RecoverySource::fresh_token_for_generation(nonce, account, character, generation)?;
    let wire = encode_client_bootstrap(&ClientBootstrapValue {
        schema_revision: 1,
        character_id: CharacterId::decode(&character).map_err(debug)?,
        admission_material: token.as_bytes(),
        client_build_id: "trade-fixture",
        supported_capabilities: CAPS,
    })
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    write_frame(&mut client, &wire).await?;
    let received = read_frame(&mut server).await?;
    let admitted = admit_frame(&mut server, &received, owner, &SecureIdentifiers)
        .await
        .map_err(debug)?;
    assert!(
        matches!(
            admitted.first_entry,
            crate::gameplay_transport::connection::FirstEntryOutcome::Positioned
                | crate::gameplay_transport::connection::FirstEntryOutcome::Reconciled
        ),
        "fresh trade entry: {:?}",
        admitted.first_entry
    );
    let accepted = read_frame(&mut client).await?;
    assert_eq!(
        decode_wire_envelope(&accepted)
            .map_err(debug)?
            .message_type(),
        MessageType::ServerAccepted
    );
    Ok((admitted, server, client))
}

async fn snapshot(client: &mut DuplexStream) -> TestResult<(u64, item_view::CharacterInventory)> {
    let mut inventory = None;
    loop {
        let bytes = read_frame(client).await?;
        let frame = decode_wire_envelope(&bytes).map_err(debug)?;
        match frame.message_type() {
            MessageType::SnapshotChunk => {
                for domain in decode_snapshot_chunk(frame.payload()).map_err(debug)?.1 {
                    if domain.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                        assert!(inventory.is_none());
                        inventory = Some(
                            item_view::decode_character_inventory(domain.payload).map_err(debug)?,
                        );
                    }
                }
            }
            MessageType::SnapshotCommit => {
                return Ok((
                    frame.connection_generation(),
                    inventory.ok_or("snapshot inventory")?,
                ));
            }
            _ => {}
        }
    }
}

fn counts(inventory: &item_view::CharacterInventory, definitions: [u32; 2]) -> [u32; 2] {
    assert_eq!(inventory.entries.len(), 1);
    definitions.map(|definition| {
        inventory
            .entries
            .iter()
            .filter(|item| item.item_definition_ref.get() == definition)
            .map(|item| item.count.get())
            .sum()
    })
}

async fn send(
    client: &mut DuplexStream,
    generation: u64,
    ordinal: u64,
    payload: &[u8],
) -> TestResult {
    let frame = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id: ordinal,
            command_type: wire::COMMAND_TYPE_PLAYER_TRADE_INTENT,
            payload,
        },
    )
    .map_err(debug)?;
    write_frame(client, &frame).await?;
    Ok(())
}

async fn result(
    client: &mut DuplexStream,
    ordinal: u64,
    status: CommandStatus,
    code: wire::ResultCode,
) -> TestResult {
    loop {
        let bytes = read_frame(client).await?;
        let frame = decode_wire_envelope(&bytes).map_err(debug)?;
        if frame.message_type() == MessageType::CommandResult {
            let result = decode_command_result(frame.payload()).map_err(debug)?;
            assert_eq!(
                (result.command_id, result.status, result.payload),
                (ordinal, status, code.payload().as_slice())
            );
            return Ok(());
        }
    }
}

async fn trade_ready(client: &mut DuplexStream) -> TestResult<[u8; 16]> {
    loop {
        let bytes = read_frame(client).await?;
        let frame = decode_wire_envelope(&bytes).map_err(debug)?;
        if frame.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(frame.payload()).map_err(debug)?;
            if delta.domain_id == wire::STATE_DOMAIN_PLAYER_TRADE {
                let state = wire::decode_state(delta.payload).map_err(debug)?;
                if state.phase == 2 {
                    assert!(state.own.is_some() && state.counter.is_some());
                    return state
                        .trade_id
                        .ok_or_else(|| "trade ID absent from wire state".into());
                }
            }
        }
    }
}

fn resume_frame(lost: AdmittedSession, token: &str) -> TestResult<Vec<u8>> {
    encode_client_resume(&ClientResumeValue {
        game_session_id: lost.game_session_id,
        reconnect_material: token.as_bytes(),
        last_applied_server_sequence: lost.continuity.server_sequence,
        schema_revision: 1,
        client_build_id: "trade-fixture",
        supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
    })
    .map_err(debug)
}

async fn admit_replacement(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
) -> TestResult<(AdmittedSession, DuplexStream, DuplexStream)> {
    let token = RecoverySource::token(72)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    write_frame(&mut client, &resume_frame(lost, &token)?).await?;
    let frame = read_frame(&mut server).await?;
    let resumed = admit_frame(&mut server, &frame, owner, &SecureIdentifiers)
        .await
        .map_err(debug)?;
    assert_eq!(resumed.game_session_id, lost.game_session_id);
    assert_eq!(resumed.runtime_actor, lost.runtime_actor);
    assert_eq!(
        resumed.continuity.connection_generation,
        lost.continuity.connection_generation + 1
    );
    assert_eq!(resumed.continuity.next_command_id, CONFIRM + 1);
    let accepted = read_frame(&mut client).await?;
    assert_eq!(
        decode_wire_envelope(&accepted)
            .map_err(debug)?
            .message_type(),
        MessageType::ServerResumeAccepted
    );
    Ok((resumed, server, client))
}

async fn resume(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    payload: &[u8],
    definitions: [u32; 2],
    outcome: wire::ResultCode,
) -> TestResult<AdmittedSession> {
    let (resumed, mut server, mut client) = admit_replacement(owner, lost).await?;
    let driving = async {
        let (generation, inventory) = snapshot(&mut client).await?;
        assert_eq!(generation, resumed.continuity.connection_generation);
        assert_eq!(counts(&inventory, definitions), [0, FOOD_COUNT]);
        send(&mut client, generation, CONFIRM, payload).await?;
        result(
            &mut client,
            CONFIRM,
            CommandStatus::DuplicateReplay,
            outcome,
        )
        .await?;
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, checked) = tokio::join!(
        Box::pin(serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS)),
        driving
    );
    checked?;
    let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
        return Err(format!("replacement connection ended with {end:?}").into());
    };
    assert_eq!(ended.continuity.next_command_id, CONFIRM + 1);
    Ok(ended)
}

async fn blocked_writer(pool: &sqlx::PgPool, blocker: i32) -> TestResult<i32> {
    Ok(tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            if let Some(pid) = sqlx::query_scalar("SELECT pid FROM pg_stat_activity WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid)) AND query LIKE 'INSERT INTO game_item_audit_outbox%'")
                .bind(blocker).fetch_optional(pool).await? {
                return Ok::<_, sqlx::Error>(pid);
            }
            tokio::task::yield_now().await;
        }
    }).await.map_err(|_| "confirm did not reach the blocked outbox INSERT")??)
}
