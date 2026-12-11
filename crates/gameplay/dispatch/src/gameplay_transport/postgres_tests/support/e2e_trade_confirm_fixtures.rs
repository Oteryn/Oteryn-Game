use super::{Dependencies, Harness, TestResult, debug, fixture, id, maintain_ready};
use crate::bestiary_postgres_harness::{publish_readiness_for_scope, scope};
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
    RuntimeScopeAssignmentWriter,
};
use crate::foundation::{ChannelRuntimeV1, CharacterId, CommandId, CommandRef};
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
use serde_json::Value;
use std::time::{Duration, Instant};
use tokio::io::{AsyncWriteExt, DuplexStream};

use super::house_transfer_fixtures::{RecoverySource, create_other_house_owner};

const GOLD: &str = "oteryn:item.tibia.i3031";
const FOOD: &str = "oteryn:item.tibia.i3607";
const GOLD_COUNT: u32 = 37;
const FOOD_COUNT: u32 = 3;
const CAPS: &[u32] = &[4, 6, 21, 60];
const DEADLINE: Duration = Duration::from_secs(180);
const CONFIRM: u64 = 2;

pub(super) fn run(case: &'static str, after_commit: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    eprintln!("{case} start elapsed_ms=0");
    let result = super::antidup::run_case(case, move || {
        fixture::run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "trade_confirm", true, false).await?;
            let result = tokio::time::timeout(DEADLINE, Box::pin(scenario(&h, after_commit))).await;
            h.cleanup().await?;
            result?
        })
    });
    eprintln!("{case} end elapsed_ms={}", started.elapsed().as_millis());
    result
}

async fn scenario(h: &Harness, after_commit: bool) -> TestResult {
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
        Some(include_bytes!(
            "../../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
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
    let accounts = [id(40), id(120)];
    let (a, mut server_a, mut client_a) = fresh(&owner, accounts[0], characters[0], 51, 1).await?;
    let (b, mut server_b, mut client_b) = fresh(&owner, accounts[1], characters[1], 52, 1).await?;
    let target = |session: AdmittedSession| -> TestResult<EntityRef> {
        let actor = session
            .runtime_actor
            .ok_or("trade requires a positioned actor")?;
        Ok(EntityRef {
            identity: actor.placement_identity(),
            generation: actor.actor_local_generation(),
        })
    };
    let baseline = ledger(&h.pool).await?;
    for key in ["trades", "receipts", "participants", "quantity_evidence"] {
        assert_eq!(baseline[key], serde_json::json!([]));
    }
    let mut serve_a = Box::pin(serve_admitted(&mut server_a, a, &owner, IDLE_LIVENESS));
    let mut serve_b = Box::pin(serve_admitted(&mut server_b, b, &owner, IDLE_LIVENESS));

    // The test root has one foreground holder. Finish each initial snapshot
    // before lending that holder to the other connection's snapshot reads.
    let (_, a_items) = tokio::select! {
        end = &mut serve_a => return Err(format!("first trader ended during snapshot: {end:?}").into()),
        snapshot = snapshot(&mut client_a) => snapshot?,
    };
    let (_, b_items) = tokio::select! {
        end = &mut serve_b => return Err(format!("second trader ended during snapshot: {end:?}").into()),
        snapshot = snapshot(&mut client_b) => snapshot?,
    };
    assert_eq!(counts(&a_items, definitions), [GOLD_COUNT, 0]);
    assert_eq!(counts(&b_items, definitions), [0, FOOD_COUNT]);

    let trade_id = tokio::select! {
        end = &mut serve_a => return Err(format!("first trader ended during offers: {end:?}").into()),
        end = &mut serve_b => return Err(format!("second trader ended during offers: {end:?}").into()),
        result = async {
            for (client, partner, inventory) in [
                (&mut client_a, target(b)?, a_items), (&mut client_b, target(a)?, b_items),
            ] {
                let item = inventory.entries.first().ok_or("offered stack")?.handle.get();
                send(client, 1, 1, &wire::encode_intent(wire::Intent::Offer { partner, item }).map_err(debug)?).await?;
                result(client, 1, CommandStatus::Accepted, wire::ResultCode::Offered).await?;
            }
            let trade_id = trade_ready(&mut client_a).await?;
            send(&mut client_b, 1, CONFIRM, &wire::encode_intent(wire::Intent::Accept { trade_id }).map_err(debug)?).await?;
            result(&mut client_b, CONFIRM, CommandStatus::Accepted, wire::ResultCode::Accepted).await?;
            Ok::<_, Box<dyn std::error::Error>>(trade_id)
        } => result?,
    };
    assert_eq!(ledger(&h.pool).await?, baseline);
    let payload = wire::encode_intent(wire::Intent::Accept { trade_id }).map_err(debug)?;
    let mut lock = h.pool.begin().await?;
    // The audit INSERT follows both custody writes in the same transaction.
    sqlx::query("LOCK TABLE game_item_audit_outbox IN SHARE MODE")
        .execute(&mut *lock)
        .await?;
    let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *lock)
        .await?;
    send(&mut client_a, 1, CONFIRM, &payload).await?;
    let writer = tokio::select! {
        end = &mut serve_a => return Err(format!("confirm ended ahead of durable writer: {end:?}").into()),
        end = &mut serve_b => return Err(format!("partner ended ahead of durable writer: {end:?}").into()),
        pid = blocked_writer(&h.pool, blocker) => pid?,
    };
    // The partner's first confirm is settled, and the second confirm holds the
    // runtime mutex in the blocked write. Cancel the partner's refresh now: a
    // queued mutex waiter that we stop polling would block the confirmer's teardown.
    drop(serve_b);
    assert_eq!(
        ledger(&h.pool).await?,
        baseline,
        "blocked writer is invisible before COMMIT"
    );
    let (settled, end) = if after_commit {
        let committing = crate::durability::with_stalled_commit_response(&mut serve_a);
        tokio::pin!(committing);
        let committed = tokio::select! {
            end = &mut committing => return Err(format!("confirm escaped the COMMIT acknowledgment stall: {end:?}").into()),
            rows = async {
                lock.rollback().await?;
                committed_ledger(&h.pool).await
            } => rows?,
        };
        client_a.shutdown().await?;
        let (end, stalled) = committing.await;
        assert!(stalled, "trade COMMIT acknowledgment was withheld");
        (committed, end)
    } else {
        client_a.shutdown().await?;
        assert!(
            sqlx::query_scalar::<_, bool>("SELECT pg_terminate_backend($1, 5000)")
                .bind(writer)
                .fetch_one(&mut *lock)
                .await?
        );
        lock.rollback().await?;
        (baseline.clone(), (&mut serve_a).await)
    };
    drop(serve_a);
    drop(server_a);
    no_confirm_result(&mut client_a).await?;
    let ConnectionEnd::AdmittedThenDisconnected(mut lost) = end else {
        return Err(format!("confirm stream ended with {end:?}").into());
    };
    let original = CommandRef::new(a.game_session_id, CommandId::new(CONFIRM).map_err(debug)?);
    // Reserving the confirm advances the stream counter. Its unresolved
    // outcome is tracked independently by the owner ingress.
    assert_eq!(lost.continuity.next_command_id, CONFIRM + 1);
    assert_eq!(ledger(&h.pool).await?, settled);
    assert!(
        owner
            .states
            .command_ingress
            .pending_reconciliation(original)
    );
    client_b.shutdown().await?;
    drop(server_b);
    maintain_ready(&h.root).await?;
    eprintln!("trade confirm stream ended; recording control loss");
    assert_eq!(
        owner.lose_control(lost, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    assert!(
        owner
            .states
            .lost
            .lock()
            .map_err(debug)?
            .contains_key(&lost.game_session_id)
    );

    let pending_after_loss = owner
        .states
        .command_ingress
        .pending_reconciliation(original);
    let first_loss = recovery_rows(h, lost).await?;
    eprintln!("trade confirm control loss published");
    assert_eq!(first_loss["epoch"], serde_json::json!(1));
    assert_eq!(first_loss["count"], serde_json::json!(0));
    for key in ["attempts", "legacy_attempts", "grants"] {
        assert_eq!(first_loss[key], serde_json::json!([]));
    }
    assert!(first_loss["prepared"].is_null());
    let commands = [
        CommandRef::new(b.game_session_id, CommandId::new(CONFIRM).map_err(debug)?),
        original,
    ];
    let mut pending_after_invalid = true;
    if after_commit {
        assert_swap(&settled, &baseline, characters, commands)?;
        let before = &first_loss;
        let token = RecoverySource::token(72)?;
        let (body, signature) = token.rsplit_once('.').ok_or("signed recovery token")?;
        let first = if signature.starts_with('A') { 'B' } else { 'A' };
        refuse(&owner, lost, &format!("{body}.{first}{}", &signature[1..])).await?;
        pending_after_invalid = owner
            .states
            .command_ingress
            .pending_reconciliation(original);
        assert_eq!(&recovery_rows(h, lost).await?, before);
        assert_eq!(ledger(&h.pool).await?, settled);
        lost = replay(&owner, lost, &payload, definitions, &token).await?;
        let resumed_rows = recovery_rows(h, lost).await?;
        assert_eq!(resumed_rows["count"], serde_json::json!(1));
        assert_eq!(resumed_rows["epoch"], before["epoch"]);
        assert_eq!(resumed_rows["deadline"], before["deadline"]);
        assert_eq!(
            resumed_rows["grants"]
                .as_array()
                .ok_or("recovery grants")?
                .len(),
            1
        );
        let attempts = resumed_rows["attempts"]
            .as_array()
            .ok_or("prepare and commit receipts")?;
        assert_eq!(attempts.len(), 2);
        assert!(resumed_rows["prepared"].is_null());
        let reservations = resumed_rows["reservations"]
            .as_array()
            .ok_or("transport reservations")?;
        assert_eq!(
            reservations.len(),
            before["reservations"]
                .as_array()
                .ok_or("original transport reservations")?
                .len()
                + 1
        );
        let grant = &resumed_rows["grants"][0];
        let attempt_ref = &grant["reconnect_attempt_ref"];
        assert!(
            attempts
                .iter()
                .all(|receipt| &receipt["attempt_ref"] == attempt_ref)
        );
        let transport = lost
            .controller
            .ok_or("replacement controller")?
            .transport
            .to_bytes();
        let transport = format!(
            "\\x{}",
            transport
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        assert!(
            reservations
                .iter()
                .any(|row| row["transport_ref"] == transport
                    && &row["reconnect_attempt_ref"] == attempt_ref
                    && row["reservation_owner"] == 1)
        );
        assert_eq!(
            ledger(&h.pool).await?,
            settled,
            "duplicate confirm changed durable effects"
        );
        assert_eq!(
            owner.lose_control(lost, Duration::ZERO, None).await,
            ControlLossResult::Recorded
        );
    }
    assert_eq!(
        owner.lose_control(b, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    // A native lane can settle an outstanding trade during loss publication.
    // The failed transaction at the wire cut left no effects. Any later
    // settlement must account for the original two confirms in one transaction.
    let settled_after_loss = ledger(&h.pool).await?;
    if after_commit {
        assert_eq!(settled_after_loss, settled);
    } else if settled_after_loss != baseline {
        assert_swap(&settled_after_loss, &baseline, characters, commands)?;
    }
    let swapped = settled_after_loss != baseline;
    let settled = settled_after_loss;
    let continuity = [recovery_rows(h, lost).await?, recovery_rows(h, b).await?];
    assert_eq!(
        continuity[0]["epoch"],
        serde_json::json!(1 + u32::from(after_commit))
    );
    assert_eq!(continuity[1]["epoch"], serde_json::json!(1));
    assert_eq!(continuity[0]["count"], serde_json::json!(0));
    assert_eq!(continuity[1]["count"], serde_json::json!(0));
    assert!(continuity.iter().all(|loss| loss["deadline"].is_i64()));
    drop(owner);
    assert!(
        sqlx::query_scalar::<_, bool>(
            "SELECT game_world_reset_publish(encode($1,'hex')::uuid,0,$2,$3,$2,$4,$5,'[]'::jsonb,1)"
        )
        .bind(world.as_bytes().as_slice())
        .bind(active.identity().server_artifact_digest().as_slice())
        .bind(map)
        .bind(active.identity().client_artifact_digest().as_slice())
        .bind(frame_digest.as_slice())
        .fetch_one(&h.pool)
        .await?
    );
    let retirement = h
        .root
        .retiring_world_reset(world)
        .await?
        .ok_or("world retirement binding")?;

    let node = fixture::registered_node(&h.root, 2).await?;
    assert_ne!(node.fact().node_id(), h.node.fact().node_id());
    let predecessor = h
        .root
        .read_runtime_scope_predecessor(scope)
        .await
        .map_err(debug)?
        .ok_or("scope predecessor")?;
    let writer = RuntimeScopeAssignmentWriter::open(h.root.clone(), "sequencer-writer")
        .await
        .map_err(debug)?;
    let replacement = writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([82; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Replace {
                scope,
                predecessor,
                target: node.fact(),
            },
        })
        .await
        .map_err(debug)?;
    let AssignmentOutcome::Committed(replacement) = replacement else {
        return Err(format!("scope reassignment failed: {replacement:?}").into());
    };
    assert_eq!(replacement.assignment.ownership_generation, 2);
    for (session, before) in [lost, b].into_iter().zip(&continuity) {
        assert_eq!(
            &recovery_rows(h, session).await?,
            before,
            "scope reassignment changed original loss or recovery rows"
        );
    }
    h.root
        .revoke_node_registration(h.node.fact())
        .await
        .map_err(debug)?;
    h.root.claim_native_admission_source_custody(&node).await?;
    *deps.runtime.get_mut() = assign_runtime(&replacement.assignment, &node, pin.clone())?;
    let mut restarted = deps.owner_from(&h.root, &node, &authority);
    configure(&mut restarted, 2)?;
    restarted.active_generation = Some(active);
    restarted.evidence = &source.evidence;
    restarted.rooms = SeamRooms::new(Some(&deps.room), Some(&deps.room));
    refuse(&restarted, lost, &RecoverySource::token(74)?).await?;
    assert_eq!(recovery_rows(h, lost).await?, continuity[0]);
    assert_eq!(ledger(&h.pool).await?, settled);
    for rows in &continuity {
        wait_for_original_grace(&h.pool, rows).await?;
    }
    assert_eq!(
        h.root
            .finish_world_reset(&authority, &node, &retirement, &deps.room, &deps.room)
            .await
            .map_err(debug)?,
        Some(1),
        "the restarted owner must drain only expired sessions and reopen the world"
    );
    drop(restarted);
    let start = pin.entry_start();
    let reset_pin = crate::content::channel_content_pin::ChannelContentPin::from_activation(
        world,
        pin.activation_sequence() + 1,
        pin.server_artifact_digest(),
        pin.client_artifact_digest(),
        pin.frame_binding_digest(),
        pin.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    *deps.runtime.get_mut() = assign_runtime(&replacement.assignment, &node, reset_pin)?;
    publish_readiness_for_scope(&h.pool, &h.root, &node, 2, scope).await?;
    let mut restarted = deps.owner_from(&h.root, &node, &authority);
    configure(&mut restarted, 2)?;
    restarted.active_generation = Some(active);
    restarted.evidence = &source.evidence;
    restarted.rooms = SeamRooms::new(Some(&deps.room), Some(&deps.room));
    for session in [lost, b] {
        let store =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone());
        assert_eq!(
            store
                .current_session(session.game_session_id)
                .await?
                .session_state(),
            crate::foundation::GameSessionState::Terminal
        );
    }
    assert_eq!(ledger(&h.pool).await?, settled);
    for side in 0..2 {
        let expect_gold = (side == 0) != swapped;
        let expected = if expect_gold {
            [GOLD_COUNT, 0]
        } else {
            [0, FOOD_COUNT]
        };
        let (fresh, mut server, mut client) = fresh(
            &restarted,
            accounts[side],
            characters[side],
            100 + u8::try_from(side)?,
            2,
        )
        .await
        .map_err(|error| {
            format!("fresh entry after scope reassignment for participant {side}: {error}")
        })?;
        assert_ne!(fresh.game_session_id, [lost, b][side].game_session_id);
        let check = async {
            let (_, inventory) = snapshot(&mut client).await?;
            assert_eq!(counts(&inventory, definitions), expected);
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (end, checked) = tokio::join!(
            Box::pin(serve_admitted(
                &mut server,
                fresh,
                &restarted,
                IDLE_LIVENESS
            )),
            check
        );
        checked?;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        assert_eq!(ledger(&h.pool).await?, settled);
    }
    if after_commit {
        assert_eq!(
            [pending_after_loss, pending_after_invalid],
            [true, true],
            "the confirm must remain pending after production loss publication and after the invalid signed resume"
        );
    }
    Ok(())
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

async fn no_confirm_result(client: &mut DuplexStream) -> TestResult {
    loop {
        let bytes = match read_frame(client).await {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        let frame = decode_wire_envelope(&bytes).map_err(debug)?;
        if frame.message_type() == MessageType::CommandResult {
            assert_ne!(
                decode_command_result(frame.payload())
                    .map_err(debug)?
                    .command_id,
                CONFIRM
            );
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

async fn refuse(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    token: &str,
) -> TestResult {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    write_frame(&mut client, &resume_frame(lost, token)?).await?;
    let frame = read_frame(&mut server).await?;
    assert!(matches!(
        admit_frame(&mut server, &frame, owner, &SecureIdentifiers).await,
        Err(ConnectionEnd::ResumeUnavailable)
    ));
    Ok(())
}

async fn replay(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    payload: &[u8],
    definitions: [u32; 2],
    token: &str,
) -> TestResult<AdmittedSession> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    write_frame(&mut client, &resume_frame(lost, token)?).await?;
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
    let driving = async {
        let (generation, inventory) = snapshot(&mut client).await?;
        assert_eq!(generation, resumed.continuity.connection_generation);
        assert_eq!(counts(&inventory, definitions), [0, FOOD_COUNT]);
        send(&mut client, generation, CONFIRM, payload).await?;
        result(
            &mut client,
            CONFIRM,
            CommandStatus::DuplicateReplay,
            wire::ResultCode::Completed,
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

async fn committed_ledger(pool: &sqlx::PgPool) -> TestResult<Value> {
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let rows = ledger(pool).await?;
            if rows["trades"] != serde_json::json!([]) {
                return Ok(rows);
            }
            tokio::task::yield_now().await;
        }
    })
    .await?
}

async fn ledger(pool: &sqlx::PgPool) -> TestResult<Value> {
    Ok(sqlx::query_scalar(
        "SELECT jsonb_build_object(
            'items', (SELECT coalesce(jsonb_agg(jsonb_build_array(i.item_instance_id, e.character_id,
                 e.parent_item_instance_id, i.definition_production_key, i.quantity, i.lifecycle)
                 ORDER BY i.item_instance_id), '[]') FROM game_item_instances i
                 LEFT JOIN game_item_container_entries e USING(item_instance_id)
                 WHERE i.definition_production_key IN ($1, $2)
                   AND (e.character_id IS NOT NULL OR uuid_send(i.item_instance_id) IN ($3,$4))),
            'quantity_evidence', (SELECT coalesce(jsonb_agg(to_jsonb(row) ORDER BY item_instance_id,transaction_id), '[]')
                 FROM game_item_transfer_quantity_evidence row WHERE uuid_send(item_instance_id) IN ($3,$4)),
            'audit', (SELECT coalesce(jsonb_agg(to_jsonb(row) ORDER BY event_id), '[]') FROM game_item_audit_outbox row
                 WHERE uuid_send(item_instance_id) IN ($3,$4)
                    OR EXISTS(SELECT 1 FROM game_item_container_entries e WHERE e.item_instance_id=row.item_instance_id)
                    OR EXISTS(SELECT 1 FROM game_item_container_slots b WHERE b.item_instance_id=row.item_instance_id)),
            'trades', (SELECT coalesce(jsonb_agg(to_jsonb(row) ORDER BY occurrence_id), '[]') FROM game_player_trades row),
            'receipts', (SELECT coalesce(jsonb_agg(to_jsonb(row) ORDER BY occurrence_id,side), '[]') FROM game_player_trade_receipts row),
            'participants', (SELECT coalesce(jsonb_agg(to_jsonb(row) ORDER BY occurrence_id,side), '[]') FROM game_player_trade_participants row),
            'bank', (SELECT coalesce(jsonb_agg(to_jsonb(row)), '[]') FROM game_account_bank_balances row),
            'bank_entries', (SELECT coalesce(jsonb_agg(to_jsonb(row)), '[]') FROM game_account_bank_entries row),
            'inbox', (SELECT coalesce(jsonb_agg(to_jsonb(row)), '[]') FROM game_character_inbox_counters row),
            'containers', (SELECT coalesce(jsonb_agg(to_jsonb(row) ORDER BY item_instance_id), '[]') FROM game_item_container_slots row)
        )"
    ).bind(GOLD).bind(FOOD).bind(id(91).as_slice()).bind(id(93).as_slice()).fetch_one(pool).await?)
}

fn assert_swap(
    after: &Value,
    before: &Value,
    characters: [[u8; 16]; 2],
    commands: [CommandRef; 2],
) -> TestResult {
    use crate::gameplay_transport::canonical_uuid;
    use serde_json::json;
    let expected = |swapped| {
        let [a, b] = characters.map(|character| canonical_uuid(&character));
        let [bag_a, bag_b] = [canonical_uuid(&id(90)), canonical_uuid(&id(92))];
        let (gold_owner, food_owner, gold_bag, food_bag) = if swapped {
            (b, a, bag_b, bag_a)
        } else {
            (a, b, bag_a, bag_b)
        };
        json!([
            [
                canonical_uuid(&id(91)),
                gold_owner,
                gold_bag,
                GOLD,
                GOLD_COUNT,
                1
            ],
            [
                canonical_uuid(&id(93)),
                food_owner,
                food_bag,
                FOOD,
                FOOD_COUNT,
                1
            ],
        ])
    };
    assert_eq!(before["items"], expected(false));
    assert_eq!(after["items"], expected(true));
    let trades = after["trades"].as_array().ok_or("trade rows")?;
    let receipts = after["receipts"].as_array().ok_or("receipt rows")?;
    let participants = after["participants"].as_array().ok_or("participant rows")?;
    assert_eq!(
        (trades.len(), receipts.len(), participants.len()),
        (1, 2, 2)
    );
    let trade = &trades[0];
    for (side, ((receipt, participant), command)) in
        receipts.iter().zip(participants).zip(commands).enumerate()
    {
        let from = 1 - side;
        assert_eq!(receipt["occurrence_id"], trade["occurrence_id"]);
        assert_eq!(participant["occurrence_id"], trade["occurrence_id"]);
        assert_eq!(receipt["item_instance_id"], before["items"][from][0]);
        assert_eq!(receipt["source_character_id"], before["items"][from][1]);
        assert_eq!(receipt["destination_character_id"], after["items"][from][1]);
        assert_eq!(receipt["destination_parent"], after["items"][from][2]);
        assert!(
            receipt["destination_capacity"]
                .as_u64()
                .is_some_and(|capacity| capacity >= 1)
        );
        assert_eq!(participant["character_id"], receipt["source_character_id"]);
        assert_eq!(
            participant["game_session_id"],
            json!(canonical_uuid(command.game_session_id().as_bytes()))
        );
        assert_eq!(participant["command_id"], json!(command.command_id().get()));
    }
    let quantities = after["quantity_evidence"]
        .as_array()
        .ok_or("transfer quantity evidence")?;
    assert_eq!(quantities.len(), 2);
    for (index, row) in quantities.iter().enumerate() {
        assert_eq!(row["transaction_id"], trade["transaction_id"]);
        assert_eq!(row["item_instance_id"], before["items"][index][0]);
        assert_eq!(row["quantity_before"], before["items"][index][4]);
    }
    let audit_before = before["audit"].as_array().ok_or("before audit")?;
    let audit_after = after["audit"].as_array().ok_or("after audit")?;
    assert_eq!(audit_after.len(), audit_before.len() + 1);
    assert!(audit_before.iter().all(|row| audit_after.contains(row)));
    let audit = audit_after
        .iter()
        .find(|row| row["event_id"] == trade["event_id"])
        .ok_or("trade outbox event missing")?;
    assert_eq!(audit["item_instance_id"], receipts[0]["item_instance_id"]);
    assert_eq!(audit["transaction_id"], trade["transaction_id"]);
    assert_eq!(audit["envelope_sha256"], trade["envelope_sha256"]);
    for untouched in ["bank", "bank_entries", "inbox", "containers"] {
        assert_eq!(
            after[untouched], before[untouched],
            "{untouched} changed during trade"
        );
    }
    Ok(())
}

async fn recovery_rows(h: &Harness, session: AdmittedSession) -> TestResult<Value> {
    Ok(sqlx::query_scalar(
        "SELECT jsonb_build_object('epoch', control_loss_epoch, 'deadline', original_grace_deadline,
            'count', attempt_count, 'prepared', prepared_attempt_ref,
            'reservations', (SELECT coalesce(jsonb_agg(to_jsonb(r) ORDER BY transport_ref), '[]')
              FROM game_durability_transport_ref_reservations r WHERE r.game_session_id = s.game_session_id),
            'grants', (SELECT coalesce(jsonb_agg(to_jsonb(g) ORDER BY recovery_grant_nonce), '[]')
              FROM game_durability_recovery_grant_consumptions g WHERE g.game_session_id = s.game_session_id),
            'legacy_attempts', (SELECT coalesce(jsonb_agg(to_jsonb(a) ORDER BY reconnect_attempt_ref), '[]')
              FROM game_durability_reconnect_attempts a WHERE a.game_session_id = s.game_session_id),
            'attempts', (SELECT coalesce(jsonb_agg(to_jsonb(r) || jsonb_build_object(
                'attempt_ref', substring(r.operation_key from octet_length(r.operation_key)-7))
                ORDER BY r.operation_key), '[]')
              FROM game_durability_admission_lifecycle_receipts r
              CROSS JOIN (VALUES ('complete-reconnect-prepare-v1'), ('complete-reconnect-commit-v1')) p(phase)
              WHERE substring(r.operation_key for length(p.phase)+16) =
                    convert_to(p.phase,'UTF8') || uuid_send(s.game_session_id)))
         FROM game_durability_reconnect_sessions s WHERE game_session_id=encode($1,'hex')::uuid"
    ).bind(session.game_session_id.as_bytes().as_slice()).fetch_one(&h.pool).await?)
}

async fn wait_for_original_grace(pool: &sqlx::PgPool, rows: &Value) -> TestResult {
    let deadline = rows["deadline"]
        .as_i64()
        .ok_or("original reconnect deadline")?;
    let now: f64 = sqlx::query_scalar("SELECT extract(epoch FROM clock_timestamp())::float8")
        .fetch_one(pool)
        .await?;
    let remaining = (deadline as f64 + 1.0 - now).max(0.0);
    tokio::time::sleep(Duration::from_secs_f64(remaining)).await;
    Ok(())
}
