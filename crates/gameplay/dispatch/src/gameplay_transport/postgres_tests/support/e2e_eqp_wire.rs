use super::{
    TestResult,
    fixture::{Harness, debug, id},
    house_transfer_fixtures::RecoverySource,
    maintain_ready,
};
use crate::foundation::{AuthenticatedTransportRefV1, CommandId, CommandRef, GameSessionId};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{
        AdmittedSession, ConnectionEnd, ConnectionIdentifiers, ControlLossResult, IDLE_LIVENESS,
        admit_frame, serve_admitted,
    },
    tcp_tls::{read_frame, write_frame},
};
use oteryn_protocol_oteryn::{
    self as wire, ClientCommandValue, CommandStatus, MessageType,
    item_view::{self, CharacterInventory},
    recovery::{ClientResumeValue, encode_client_resume},
};
use std::num::NonZeroU32;
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

pub(super) fn select_capabilities() -> TestResult<SelectedCapabilities> {
    SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 12, 14, 39, 179])
        .ok_or_else(|| "item continuity capability selection".into())
}

pub(super) fn command_ref(admitted: AdmittedSession, ordinal: u64) -> TestResult<CommandRef> {
    Ok(CommandRef::new(
        admitted.game_session_id,
        CommandId::new(ordinal).map_err(debug)?,
    ))
}

pub(super) fn disconnected(end: ConnectionEnd, stream: &str) -> TestResult<AdmittedSession> {
    match end {
        ConnectionEnd::AdmittedThenDisconnected(admitted) => Ok(admitted),
        _ => Err(format!("{stream} stream ended with {end:?}").into()),
    }
}

pub(super) async fn publish_loss(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
) -> TestResult {
    use crate::{durability::fresh_admission::FreshAdmissionStore, foundation::GameSessionState};
    maintain_ready(owner.root).await?;
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let store = FreshAdmissionStore::from_root(owner.root.clone());
    let current = store.current_session(lost.game_session_id).await?;
    assert_eq!(current.session_state(), GameSessionState::Reconnectable);
    assert_eq!(current.current_transport(), None);
    let epoch = current
        .current_control_loss_epoch()
        .ok_or("published control loss epoch")?;
    let (receipt, _) = store
        .owning_loss(lost.game_session_id, epoch)
        .await?
        .ok_or("durable owning loss receipt")?;
    assert_eq!(
        receipt
            .observation
            .session
            .current_connection_generation()
            .get(),
        lost.continuity.connection_generation
    );
    Ok(())
}

async fn read_snapshot_payload(
    client: &mut DuplexStream,
    generation: u64,
    kind: MessageType,
) -> TestResult<Vec<u8>> {
    let frame = read_frame(client).await?;
    let envelope = wire::decode_wire_envelope(&frame)?;
    envelope.validate(wire::Direction::ServerToClient, true)?;
    if envelope.message_type() != kind || envelope.connection_generation() != generation {
        return Err(format!("expected {kind:?} for snapshot generation {generation}").into());
    }
    Ok(envelope.payload().to_vec())
}

pub(super) async fn read_snapshot_body(
    client: &mut DuplexStream,
    generation: u64,
) -> TestResult<Vec<u8>> {
    let begin = wire::decode_snapshot_begin(
        &read_snapshot_payload(client, generation, MessageType::SnapshotBegin).await?,
    )?;
    let mut body = Vec::new();
    for expected_index in 0..begin.chunk_count {
        let chunk = read_snapshot_payload(client, generation, MessageType::SnapshotChunk).await?;
        if wire::decode_snapshot_id(&chunk)? != begin.snapshot_id {
            return Err("snapshot chunk id does not match begin".into());
        }
        let (index, bytes) = wire::decode_snapshot_chunk_framing(&chunk)?;
        if index != expected_index {
            return Err("snapshot chunk index is not contiguous".into());
        }
        if u64::try_from(body.len() + bytes.len())? > begin.total_encoded_bytes {
            return Err("snapshot exceeds declared length".into());
        }
        body.extend_from_slice(bytes);
    }
    if u64::try_from(body.len())? != begin.total_encoded_bytes {
        return Err("snapshot length does not match begin".into());
    }
    let commit = read_snapshot_payload(client, generation, MessageType::SnapshotCommit).await?;
    if wire::decode_snapshot_id(&commit)? != begin.snapshot_id {
        return Err("snapshot commit id does not match begin".into());
    }
    Ok(body)
}

pub(super) async fn read_inventory_snapshot(
    client: &mut DuplexStream,
    generation: u64,
) -> TestResult<CharacterInventory> {
    let body = read_snapshot_body(client, generation).await?;
    let domains = wire::decode_snapshot_body(&body)?;
    let domain = domains
        .iter()
        .find(|domain| domain.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY)
        .ok_or("snapshot inventory missing")?;
    item_view::decode_character_inventory_with_equip_drop(domain.payload, true).map_err(debug)
}

pub(super) fn assert_inventory(
    inventory: &CharacterInventory,
    gold: NonZeroU32,
    item: NonZeroU32,
    carried: u32,
    equipped: u32,
) {
    let count = |key| {
        inventory
            .entries
            .iter()
            .filter(|entry| entry.item_definition_ref == key)
            .map(|entry| entry.count.get())
            .sum::<u32>()
    };
    assert_eq!(count(gold), 37, "snapshot carried gold");
    assert_eq!(count(item), carried, "snapshot direct inventory custody");
    assert_eq!(
        inventory
            .equipment
            .iter()
            .filter(|entry| entry.item.item_definition_ref == item)
            .map(|entry| entry.item.count.get())
            .sum::<u32>(),
        equipped,
        "snapshot equipped custody"
    );
}

pub(super) async fn send_command(
    client: &mut DuplexStream,
    generation: u64,
    ordinal: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult {
    let frame = wire::encode_client_command(
        generation,
        &ClientCommandValue {
            command_id: ordinal,
            command_type: kind,
            payload,
        },
    )?;
    write_frame(client, &frame).await?;
    Ok(())
}

pub(super) async fn assert_no_result(client: &mut DuplexStream, ordinal: u64) -> TestResult {
    loop {
        let frame = match read_frame(client).await {
            Ok(frame) => frame,
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        let envelope = wire::decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            assert_ne!(
                wire::decode_command_result(envelope.payload())?.command_id,
                ordinal,
                "unexpected command result for ordinal {ordinal}"
            );
        }
    }
}

pub(super) async fn read_result(
    client: &mut DuplexStream,
    generation: u64,
    ordinal: u64,
    status: CommandStatus,
) -> TestResult<Vec<u8>> {
    loop {
        let frame = read_frame(client).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = wire::decode_command_result(envelope.payload())?;
            assert_eq!(envelope.connection_generation(), generation);
            assert_eq!((result.command_id, result.status), (ordinal, status));
            return Ok(result.payload.to_vec());
        }
    }
}

struct Transport(AuthenticatedTransportRefV1);

impl Transport {
    fn new(nonce: u8) -> TestResult<Self> {
        Ok(Self(
            AuthenticatedTransportRefV1::decode(&[nonce; 16]).map_err(debug)?,
        ))
    }
}

impl ConnectionIdentifiers for Transport {
    fn game_session_id(&self) -> Option<GameSessionId> {
        None
    }
    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        Some(self.0)
    }
}

fn resume_frame(lost: AdmittedSession, token: &str) -> TestResult<Vec<u8>> {
    Ok(encode_client_resume(&ClientResumeValue {
        game_session_id: lost.game_session_id,
        reconnect_material: token.as_bytes(),
        last_applied_server_sequence: lost.continuity.server_sequence,
        schema_revision: 1,
        client_build_id: "item-continuity",
        supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
    })?)
}

pub(super) async fn refuse_resume(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    nonce: u8,
    corrupt_signature: bool,
) -> TestResult<String> {
    let before = reconnect_rows(&h.pool, lost.game_session_id, nonce).await?;
    assert!(!before.candidate_reserved);
    let signed = RecoverySource::token(nonce)?;
    let token = if corrupt_signature {
        let (claims, signature) = signed.rsplit_once('.').ok_or("recovery signature")?;
        let first = if signature.starts_with('A') { 'B' } else { 'A' };
        format!("{claims}.{first}{}", &signature[1..])
    } else {
        signed.clone()
    };
    maintain_ready(owner.root).await?;
    let (mut server, _client) = tokio::io::duplex(1 << 20);
    let outcome = admit_frame(
        &mut server,
        &resume_frame(lost, &token)?,
        owner,
        &Transport::new(nonce)?,
    )
    .await;
    assert!(
        matches!(outcome, Err(ConnectionEnd::ResumeUnavailable)),
        "expected resume refusal, got {outcome:?}"
    );
    let after = reconnect_rows(&h.pool, lost.game_session_id, nonce).await?;
    assert_eq!(
        after.grants, before.grants,
        "refusal consumes no recovery grant"
    );
    assert_eq!(
        after, before,
        "refusal leaves grace, retained attempts and transport reservations unchanged"
    );
    Ok(signed)
}

#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
struct ReconnectRows {
    attempt_count: i16,
    prepared: Option<Vec<u8>>,
    loss_epoch: Option<String>,
    grace_deadline: Option<i64>,
    candidate_reserved: bool,
    reservations: serde_json::Value,
    grants: serde_json::Value,
    retained: serde_json::Value,
    lifecycle_attempts: serde_json::Value,
    loss_continuity: serde_json::Value,
}

async fn reconnect_rows(
    pool: &sqlx::PgPool,
    session: GameSessionId,
    nonce: u8,
) -> TestResult<ReconnectRows> {
    Ok(sqlx::query_as(
        "SELECT attempt_count, prepared_attempt_ref AS prepared,
         control_loss_epoch::text AS loss_epoch, original_grace_deadline AS grace_deadline,
         EXISTS(SELECT 1 FROM game_durability_transport_ref_reservations
                WHERE transport_ref=$2) AS candidate_reserved,
         (SELECT coalesce(jsonb_agg(to_jsonb(r) ORDER BY transport_ref),'[]')
            FROM game_durability_transport_ref_reservations r WHERE r.game_session_id=s.game_session_id) AS reservations,
         (SELECT coalesce(jsonb_agg(to_jsonb(g) ORDER BY recovery_grant_nonce),'[]')
            FROM game_durability_recovery_grant_consumptions g
            WHERE g.game_session_id=s.game_session_id OR g.recovery_grant_nonce=$3) AS grants,
         (SELECT coalesce(jsonb_agg(to_jsonb(a) ORDER BY reconnect_attempt_ref),'[]')
            FROM game_durability_reconnect_attempts a WHERE a.game_session_id=s.game_session_id) AS retained,
         (SELECT coalesce(jsonb_agg(to_jsonb(l) ORDER BY operation_key),'[]')
            FROM game_durability_admission_lifecycle_receipts l
            WHERE EXISTS(SELECT 1 FROM (VALUES ('complete-reconnect-prepare-v1'), ('complete-reconnect-commit-v1')) phases(phase)
                         WHERE substring(operation_key FOR octet_length(convert_to(phase, 'UTF8'))+16)
                             = convert_to(phase, 'UTF8') || uuid_send(s.game_session_id))) AS lifecycle_attempts,
         (SELECT coalesce(jsonb_agg(to_jsonb(c) ORDER BY c.control_loss_epoch),'[]')
            FROM game_durability_control_loss_continuity c
            WHERE c.character_id=s.character_id) AS loss_continuity
         FROM game_durability_reconnect_sessions s
         WHERE game_session_id=encode($1,'hex')::uuid",
    ).bind(session.as_bytes().as_slice()).bind([nonce; 16].as_slice()).bind([nonce; 32].as_slice()).fetch_one(pool).await?)
}

pub(super) struct Replay<'a> {
    pub(super) ordinal: u64,
    pub(super) kind: u32,
    pub(super) payload: &'a [u8],
    pub(super) target: Option<(NonZeroU32, NonZeroU32)>,
}

pub(super) async fn signed_successor(
    pool: &sqlx::PgPool,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    (nonce, token): (u8, &str),
    original: &Replay<'_>,
) -> TestResult<(AdmittedSession, CharacterInventory, Vec<u8>)> {
    let before = reconnect_rows(pool, lost.game_session_id, nonce).await?;
    assert_eq!(before.attempt_count, 0);
    assert_eq!(before.prepared, None);
    assert!(!before.candidate_reserved);
    maintain_ready(owner.root).await?;
    let frame = resume_frame(lost, token)?;
    let generation = lost.continuity.connection_generation + 1;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let frame = read_frame(&mut server).await?;
        let admitted = admit_frame(&mut server, &frame, owner, &Transport::new(nonce)?)
            .await
            .map_err(debug)?;
        assert_eq!(admitted.game_session_id, lost.game_session_id);
        assert_eq!(admitted.runtime_actor, lost.runtime_actor);
        assert_eq!(admitted.continuity.connection_generation, generation);
        assert_eq!(
            admitted.continuity.selected_capabilities,
            lost.continuity.selected_capabilities
        );
        assert_eq!(admitted.continuity.next_command_id, original.ordinal + 1);
        let end = disconnected(
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await,
            "successor",
        )?;
        drop(server);
        assert_eq!(
            end.continuity.next_command_id,
            original.ordinal + 1 + u64::from(original.target.is_some())
        );
        Ok::<_, Box<dyn std::error::Error>>(end)
    };
    let driving = async {
        write_frame(&mut client, &frame).await?;
        let accepted = read_frame(&mut client).await?;
        let envelope = wire::decode_wire_envelope(&accepted)?;
        assert_eq!(envelope.message_type(), MessageType::ServerResumeAccepted);
        let inventory = read_inventory_snapshot(&mut client, generation).await?;
        send_command(
            &mut client,
            generation,
            original.ordinal,
            original.kind,
            original.payload,
        )
        .await?;
        let reply = read_result(
            &mut client,
            generation,
            original.ordinal,
            CommandStatus::DuplicateReplay,
        )
        .await?;
        if let Some((bag, item)) = original.target {
            assert_target_contents(
                &mut client,
                &inventory,
                generation,
                original.ordinal + 1,
                bag,
                item,
            )
            .await?;
        }
        client.shutdown().await?;
        assert_no_result(&mut client, original.ordinal).await?;
        Ok::<_, Box<dyn std::error::Error>>((inventory, reply))
    };
    let (end, (inventory, reply)) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(serving, driving)
    })
    .await??;
    let after = reconnect_rows(pool, lost.game_session_id, nonce).await?;
    assert_eq!(after.attempt_count, before.attempt_count + 1);
    assert_eq!(after.prepared, None);
    assert!(after.candidate_reserved);
    let matching_grant_and_transport: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_durability_recovery_grant_consumptions g
         JOIN game_durability_transport_ref_reservations r USING(game_session_id,reconnect_attempt_ref)
         WHERE g.game_session_id=encode($1,'hex')::uuid AND g.recovery_grant_nonce=$2 AND r.transport_ref=$3)",
    )
    .bind(lost.game_session_id.as_bytes().as_slice())
    .bind([nonce; 32].as_slice())
    .bind([nonce; 16].as_slice())
    .fetch_one(pool)
    .await?;
    assert!(
        matching_grant_and_transport,
        "signed resume binds the offered grant and transport to the same attempt"
    );
    assert_added_rows(
        &before.grants,
        &after.grants,
        1,
        "signed resume consumes exactly one grant",
    );
    assert_added_rows(
        &before.reservations,
        &after.reservations,
        1,
        "signed resume reserves exactly one transport",
    );
    assert_added_rows(
        &before.lifecycle_attempts,
        &after.lifecycle_attempts,
        2,
        "one retained prepare and commit",
    );
    assert_eq!(after.retained, before.retained);
    Ok((end, inventory, reply))
}

fn assert_added_rows(
    before: &serde_json::Value,
    after: &serde_json::Value,
    count: usize,
    message: &str,
) {
    let before_len = before.as_array().map(Vec::len);
    assert_eq!(
        after.as_array().map(Vec::len),
        before_len.map(|length| length + count),
        "{message}"
    );
    assert!(
        before.as_array().is_some_and(|rows| rows
            .iter()
            .all(|row| after.as_array().is_some_and(|next| next.contains(row)))),
        "{message}"
    );
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Durable {
    pub(super) placement: (i64, i64, i64),
    pub(super) custody_rows: serde_json::Value,
    pub(super) instances: i64,
    pub(super) gold: i64,
    pub(super) receipts: (i64, i64),
    pub(super) audit: serde_json::Value,
    pub(super) timed: serde_json::Value,
    pub(super) unchanged_values: serde_json::Value,
    pub(super) equipment_revision: i64,
    pub(super) bag_occupancy: (i64, i64),
    pub(super) move_capacity: Option<i16>,
}

pub(super) async fn durable(pool: &sqlx::PgPool, session: GameSessionId) -> TestResult<Durable> {
    // All items in this per-case database belong to Fixture Hero. Include the
    // complete audit rows even when the expected delta for the command is zero.
    let (source, target, equipment, instances, gold, equips, moves, audit, timed, values, revision, source_used, target_used, move_capacity, custody_rows) = sqlx::query_as(
        "SELECT
           (SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=item AND parent_item_instance_id=source),
           (SELECT count(*) FROM game_item_nested_entries WHERE item_instance_id=item AND parent_item_instance_id=target),
           (SELECT count(*) FROM game_character_equipment_slots WHERE item_instance_id=item AND character_id=hero),
           (SELECT count(*) FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=(SELECT definition_production_key FROM game_item_instances WHERE item_instance_id=item)),
           (SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id) WHERE e.character_id=hero AND i.definition_production_key='oteryn:item.tibia.i3031'),
           (SELECT count(*) FROM game_character_equipment_receipts WHERE game_session_id=original),
           (SELECT count(*) FROM game_item_loop_move_receipts WHERE game_session_id=original),
           jsonb_build_object(
             'item', (SELECT coalesce(jsonb_agg(to_jsonb(a) ORDER BY event_id),'[]') FROM game_item_audit_outbox a),
             'equipment', (SELECT coalesce(jsonb_agg(to_jsonb(a) ORDER BY a.event_id),'[]')
                           FROM game_character_equipment_audit_outbox a
                           JOIN game_character_equipment_receipts r USING(event_id,transaction_id)
                           WHERE r.character_id=hero)),
           jsonb_build_array(
             (SELECT to_jsonb(t) FROM game_item_timed_states t WHERE item_instance_id=item),
             (SELECT coalesce(jsonb_agg(to_jsonb(w) ORDER BY expected_revision, transaction_id),'[]') FROM game_item_timed_state_writes w WHERE item_instance_id=item)),
           jsonb_build_object(
             'coins', (SELECT jsonb_agg(to_jsonb(i) ORDER BY item_instance_id) FROM game_item_instances i WHERE definition_production_key='oteryn:item.tibia.i3031'),
             'bank', (SELECT jsonb_agg(to_jsonb(b) ORDER BY world_id) FROM game_account_bank_balances b WHERE account_id=account),
             'bank_entries', (SELECT jsonb_agg(to_jsonb(b) ORDER BY to_jsonb(b)) FROM game_account_bank_entries b WHERE account_id=account),
             'inbox', (SELECT to_jsonb(c) FROM game_character_inbox_counters c WHERE character_id=hero)),
           (SELECT revision::bigint FROM game_character_equipment_state WHERE character_id=hero),
           (SELECT count(*) FROM game_item_container_entries WHERE parent_item_instance_id=source),
           (SELECT count(*) FROM game_item_nested_entries WHERE parent_item_instance_id=target),
           (SELECT l.to_capacity FROM game_item_loop_move_lines l JOIN game_item_loop_move_receipts r USING(transaction_id)
             WHERE r.game_session_id=original AND l.item_instance_id=item AND l.to_parent_item_instance_id=target),
           jsonb_build_object(
             'item', (SELECT to_jsonb(i) FROM game_item_instances i WHERE item_instance_id=item),
             'direct', (SELECT to_jsonb(e) FROM game_item_container_entries e WHERE item_instance_id=item),
             'nested', (SELECT to_jsonb(e) FROM game_item_nested_entries e WHERE item_instance_id=item),
             'slots', (SELECT coalesce(jsonb_agg(to_jsonb(e) ORDER BY slot),'[]')
                       FROM game_character_equipment_slots e WHERE character_id=hero),
             'receipts', (SELECT coalesce(jsonb_agg(to_jsonb(r) ORDER BY command_id),'[]')
                          FROM game_character_equipment_receipts r WHERE game_session_id=original))
         FROM (SELECT encode($1,'hex')::uuid AS hero, encode($2,'hex')::uuid AS source,
                      encode($3,'hex')::uuid AS item, encode($4,'hex')::uuid AS target,
                      encode($5,'hex')::uuid AS original, encode($6,'hex')::uuid AS account) f",
    ).bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(71).as_slice()).bind(id(72).as_slice())
        .bind(session.as_bytes().as_slice()).bind(id(40).as_slice()).fetch_one(pool).await?;
    Ok(Durable {
        placement: (source, target, equipment),
        custody_rows,
        instances,
        gold,
        receipts: (equips, moves),
        audit,
        timed,
        unchanged_values: values,
        equipment_revision: revision,
        bag_occupancy: (source_used, target_used),
        move_capacity,
    })
}

// Stage the move through its deferred receipt proof before arming the fault.
// This keeps earlier snapshot and preflight commits outside the fault scope.
pub(super) async fn lose_container_commit_ack(
    pool: &sqlx::PgPool,
    serve: impl Future<Output = ConnectionEnd>,
) -> TestResult<(ConnectionEnd, bool)> {
    sqlx::raw_sql(
        "CREATE FUNCTION e2e_eqp_wait_at_move_commit() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
           PERFORM set_config('lock_timeout', '0', true);
           PERFORM pg_advisory_xact_lock(590348);
           RETURN NEW;
         END $$;
         CREATE CONSTRAINT TRIGGER e2e_eqp_move_commit_gate
          AFTER INSERT ON game_item_loop_move_receipts DEFERRABLE INITIALLY DEFERRED
          FOR EACH ROW EXECUTE FUNCTION e2e_eqp_wait_at_move_commit();",
    )
    .execute(pool)
    .await?;
    let mut blocker = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(590348)")
        .execute(&mut *blocker)
        .await?;
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *blocker)
        .await?;
    let mut serve = std::pin::pin!(serve);
    tokio::select! {
        end = &mut serve => return Err(format!("container stream ended before receipt write: {end:?}").into()),
        reached = tokio::time::timeout(Duration::from_secs(8), super::boss_activity_fixtures::wait_for_blocked_query(pool, pid)) => reached??,
    }
    blocker.rollback().await?;
    Ok(crate::durability::with_stalled_commit_response(serve).await)
}

async fn assert_target_contents(
    client: &mut DuplexStream,
    inventory: &CharacterInventory,
    generation: u64,
    ordinal: u64,
    bag: NonZeroU32,
    item: NonZeroU32,
) -> TestResult {
    use wire::container_tree as bags;
    let handle = inventory
        .entries
        .iter()
        .find(|entry| entry.item_definition_ref == bag)
        .ok_or("target bag in replacement snapshot")?
        .handle;
    let open = bags::encode_container_view_intent(&bags::ContainerViewIntent::Open {
        handle,
        replace_view: None,
    })
    .map_err(debug)?;
    send_command(
        client,
        generation,
        ordinal,
        bags::COMMAND_TYPE_CONTAINER_VIEW_INTENT,
        &open,
    )
    .await?;
    let mut opened = false;
    let mut contents = false;
    while !opened || !contents {
        let frame = read_frame(client).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::CommandResult => {
                let result = wire::decode_command_result(envelope.payload())?;
                assert_eq!(
                    (result.command_id, result.status),
                    (ordinal, CommandStatus::Accepted)
                );
                assert_eq!(
                    result.payload,
                    bags::encode_container_view_result(bags::ContainerViewOutcome::Opened)
                );
                opened = true;
            }
            MessageType::StateDelta => {
                let delta = wire::decode_state_delta(envelope.payload())?;
                if delta.domain_id == bags::STATE_DOMAIN_CONTAINER_VIEWS {
                    let views = bags::decode_container_views(delta.payload).map_err(debug)?;
                    let [view] = views.views.as_slice() else {
                        return Err("expected exactly one open target bag".into());
                    };
                    assert_eq!(view.container_handle, handle);
                    assert_eq!(view.capacity, super::e2e_eqp_cases::BAG_CAPACITY);
                    let [entry] = view.entries.as_slice() else {
                        return Err("expected exactly one item in target bag".into());
                    };
                    assert_eq!((entry.item_definition_ref, entry.count.get()), (item, 1));
                    contents = true;
                }
            }
            _ => {}
        }
    }
    Ok(())
}
