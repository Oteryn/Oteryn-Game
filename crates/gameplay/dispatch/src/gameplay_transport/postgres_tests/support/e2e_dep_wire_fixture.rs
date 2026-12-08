//! Durable Depot and Market Inbox custody through the composed gameplay connection.
use super::e2e_dep_commit_ack::Relay;
use super::e2e_dep_market::market_restart;
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoveryIdentifiers, RecoverySource, prepare_owned_session};
use super::{Dependencies, TestResult, maintain_ready, track};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    connection::{
        AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome,
        FreshAdmissionAuthority, IDLE_LIVENESS, admit_frame, serve_admitted,
    },
    tcp_tls::{read_frame, write_frame},
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_snapshot_chunk,
    decode_wire_envelope,
    depot::*,
    encode_client_command, item_view as items,
    recovery::{ClientResumeValue, encode_client_resume},
};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tokio::io::{AsyncWriteExt, DuplexStream};

#[path = "e2e_dep_wire_fixture/recovery_cases.rs"]
mod recovery_cases;
pub(super) use recovery_cases::RecoveryCheck;

pub(super) const GOLD: &str = "oteryn:item.tibia.i3031";
pub(super) const GOLD_COUNT: u32 = 23;
const CAPABILITIES: &[u32] = &[4, 6, 18, 37];
pub(super) const DEADLINE: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
pub(super) enum Case {
    LostAck { deposit: bool },
    MarketRestart,
    Recovery(RecoveryCheck),
}

pub(super) fn timed(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 64 << 20, move || {
        let _timer = CaseTimer(name, Instant::now());
        eprintln!("{name} start elapsed_ms=0");
        run(async move |admin| scenario(admin, case).await)
    })
}

struct CaseTimer(&'static str, Instant);

impl Drop for CaseTimer {
    fn drop(&mut self) {
        eprintln!("{} end elapsed_ms={}", self.0, self.1.elapsed().as_millis());
    }
}

async fn scenario(admin: String, case: Case) -> TestResult {
    let (relay, admin) = match case {
        Case::LostAck { .. }
        | Case::Recovery(
            RecoveryCheck::ChangedBinding { .. }
            | RecoveryCheck::ManualSort { .. }
            | RecoveryCheck::UnknownRevision,
        ) => {
            let (relay, admin) = Relay::start(admin).await?;
            (Some(relay), admin)
        }
        Case::MarketRestart | Case::Recovery(RecoveryCheck::Rollback) => (None, admin),
    };
    let h = Harness::create_with_admission_seed(admin, "e2e_dep_wire", true, false).await?;
    let recovery = RecoverySource::start(&h).await?;
    prepare_owned_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native item rules")?;
    let index = native.item_index().ok_or("native item index")?;
    let gold = index
        .definition_ref("Item", GOLD, "definition-r1")
        .ok_or("gold definition")?;
    let world_id = deps.admitted.world_id;
    let channel = deps.admitted.channel_id;
    let remote_town = match case {
        Case::Recovery(RecoveryCheck::ManualSort { cross_town: true }) => {
            Some(recovery_cases::REMOTE_TOWN)
        }
        _ => None,
    };
    let world = super::journal_inventory::world_with_remote_depot(world_id, channel, remote_town)?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            world.frame_binding_digest(world_id),
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: 7,
                y: 0,
                floor: 7,
            },
        )
        .ok_or("bundle room")?;
    let pin = crate::content::channel_content_pin::ChannelContentPin::from_activation(
        world_id,
        1,
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (7, 0, 7),
    );
    sqlx::query(
        "INSERT INTO game_control_scope_grants VALUES
        (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)",
    )
    .bind(world_id.as_bytes().as_slice())
    .bind(channel.as_bytes().as_slice())
    .execute(&h.pool)
    .await?;
    assert!(
        h.root
            .record_content_activation(
                &crate::durability::content_activation::ContentActivationRequest {
                    world_id,
                    channel_id: channel,
                    activation_sequence: pin.activation_sequence(),
                    previous_sequence: None,
                    server_artifact_digest: pin.server_artifact_digest(),
                    client_artifact_digest: pin.client_artifact_digest(),
                    frame_binding_digest: room.frame_binding().digest(),
                }
            )
            .await?
    );
    deps = Dependencies::with_content(pin, room, native.spell_book().clone())?;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    owner.evidence = &recovery.evidence;
    let mut admitted = deps.admitted;
    let current = super::FreshAdmissionStore::from_root(h.root.clone())
        .current_session(admitted.game_session_id)
        .await?;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let mut capabilities = CAPABILITIES.to_vec();
    if matches!(case, Case::Recovery(_)) {
        capabilities.extend([
            items::CAPABILITY_ITEM_EQUIP_DROP_V1,
            oteryn_protocol_oteryn::container_tree::CAPABILITY_CONTAINER_TREE_V1,
            items::CAPABILITY_CONTAINER_MANUAL_SORT_V1,
            CAPABILITY_CROSS_TOWN_DEPOT_V1,
        ]);
    }
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
            .ok_or("depot capabilities")?;
    if matches!(case, Case::Recovery(_)) {
        for capability in [
            items::CAPABILITY_CONTAINER_MANUAL_SORT_V1,
            CAPABILITY_CROSS_TOWN_DEPOT_V1,
        ] {
            assert!(
                admitted
                    .continuity
                    .selected_capabilities
                    .contains(capability),
                "required Depot test capability {capability}"
            );
        }
    }
    deps.runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            current.current_character_lease(),
        )
        .map_err(debug)?;
    deps.initialize(&owner).await;
    track(&owner, &deps)?;
    let outcome = match case {
        Case::LostAck { deposit } => {
            seed(&h, deposit).await?;
            lost_ack(
                &h,
                &owner,
                admitted,
                relay.as_ref().ok_or("COMMIT relay")?,
                deposit,
                gold,
            )
            .await
        }
        Case::MarketRestart => {
            seed(&h, true).await?;
            market_restart(&h, &owner, &deps, admitted, gold).await
        }
        Case::Recovery(check) => {
            recovery_cases::check(&h, &owner, admitted, relay.as_ref(), check, gold).await
        }
    };
    drop(owner);
    drop(authority);
    drop(seal);
    let cleanup = h.cleanup().await;
    outcome.and(cleanup)
}

async fn lost_ack(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    relay: &Relay,
    deposit: bool,
    gold: std::num::NonZeroU32,
) -> TestResult {
    let before = ledger(h, GOLD).await?;
    assert_eq!(before.counts, if deposit { [23, 0, 0] } else { [0, 23, 0] });
    let capacity_before = depot_capacity(h).await?;
    assert_eq!(
        capacity_before,
        if deposit {
            (1, vec![])
        } else {
            (0, vec![2, 1])
        }
    );
    let ordinal = admitted.continuity.next_command_id + 1;
    Relay::mark(&h.pool, ordinal).await?;
    let reference = CommandRef::new(
        admitted.game_session_id,
        CommandId::new(ordinal).map_err(debug)?,
    );
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async {
        let (inventory, mut sequence) = snapshot(&mut client).await?;
        let generation = admitted.continuity.connection_generation;
        let browse = DepotIntent {
            town: None,
            box_number: 1,
            page: 0,
            action: DepotAction::Browse,
        };
        send(
            &mut client,
            generation,
            ordinal - 1,
            COMMAND_TYPE_DEPOT_INTENT,
            &encode_depot_intent(browse).map_err(debug)?,
        )
        .await?;
        let (status, payload, browse_sequence) = result(&mut client, ordinal - 1).await?;
        sequence = sequence.max(browse_sequence);
        assert_eq!(status, CommandStatus::Accepted);
        let page = decode_depot_reply(&payload).map_err(debug)?;
        assert_eq!(page.outcome, DepotOutcome::Opened);
        assert_eq!(page.town, Some(16));
        let action = if deposit {
            let entry = inventory
                .entries
                .iter()
                .find(|item| item.item_definition_ref == gold)
                .ok_or("carried gold")?;
            assert_eq!(entry.count.get(), GOLD_COUNT);
            DepotAction::Deposit(entry.handle)
        } else {
            assert_eq!(page.entries.len(), 1);
            DepotAction::Withdraw(page.entries[0].ordinal)
        };
        let wire = encode_depot_intent(DepotIntent {
            action,
            town: page.town,
            ..browse
        })
        .map_err(debug)?;
        send(
            &mut client,
            generation,
            ordinal,
            COMMAND_TYPE_DEPOT_INTENT,
            &wire,
        )
        .await?;
        let mut terminal = None;
        loop {
            match read_frame(&mut client).await {
                Ok(frame) => {
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    sequence = sequence.max(envelope.server_sequence());
                    if envelope.message_type() == MessageType::CommandResult {
                        let response = decode_command_result(envelope.payload()).map_err(debug)?;
                        assert_eq!(response.command_id, ordinal);
                        terminal = Some(response.status);
                        eprintln!(
                            "DEPOT_FIRST_TERMINAL ordinal={ordinal} status={:?} reply={:?}",
                            response.status,
                            decode_depot_reply(response.payload)
                        );
                        client.shutdown().await?;
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error.into()),
            }
        }
        Ok::<_, Box<dyn std::error::Error>>((wire, sequence, terminal))
    };
    let (end, driven) =
        tokio::time::timeout(DEADLINE, async { tokio::join!(serving, driving) }).await?;
    let (wire, sequence, terminal) = driven?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("first depot stream ended with {end:?}").into());
    };
    assert!(
        relay.withheld.load(Ordering::SeqCst),
        "PostgreSQL must complete the depot COMMIT"
    );
    maintain_ready(&h.root).await?;
    let committed = ledger(h, GOLD).await?;
    let counts = if deposit { [0, 23, 0] } else { [23, 0, 0] };
    assert_commit(&before, &committed, counts)?;
    let capacity_after = depot_capacity(h).await?;
    assert_eq!(
        capacity_after,
        if deposit {
            (0, vec![2, 1])
        } else {
            (1, vec![2, 0])
        }
    );
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let reconnect_before = reconnect_state(h, lost, 72).await?;
    assert_eq!(reconnect_before.summary(), (1, 0, false));
    assert!(reconnect_before.grants.is_empty());
    assert!(reconnect_before.attempts.is_empty());
    let pending = owner
        .states
        .command_ingress
        .pending_reconciliation(reference);
    eprintln!(
        "DEPOT_COMMIT_PROOF ordinal={ordinal} terminal={terminal:?} pending={pending} counts={counts:?}"
    );
    let token = RecoverySource::token(72)?;
    let (claims, signature) = token.rsplit_once('.').ok_or("recovery signature")?;
    let first = if signature.starts_with('A') { 'B' } else { 'A' };
    let corrupt = format!("{claims}.{first}{}", &signature[1..]);
    refused_resume(owner, lost, sequence, 72, &corrupt).await?;
    assert_eq!(reconnect_state(h, lost, 72).await?, reconnect_before);
    assert_eq!(depot_capacity(h).await?, capacity_after);
    assert_eq!(ledger(h, GOLD).await?, committed);
    let after_refusal = owner
        .states
        .command_ingress
        .pending_reconciliation(reference);
    assert_eq!(
        (terminal, pending, after_refusal),
        (None, true, true),
        "the original stream has no terminal result and invalid credentials leave its ordinal pending"
    );

    let (_, reply, chunks) = super::item_mutation_receipt::resume_replay_command_with_snapshot(
        owner,
        lost,
        reference,
        COMMAND_TYPE_DEPOT_INTENT,
        &wire,
        sequence,
    )
    .await?;
    let replay = decode_depot_reply(&reply).map_err(debug)?;
    assert_eq!(
        (replay.outcome, replay.town, replay.box_number, replay.page),
        (DepotOutcome::Moved, Some(16), 1, 0)
    );
    assert_eq!(replay.total, if deposit { 1 } else { 0 });
    let expected_entries = if deposit {
        vec![DepotEntry {
            ordinal: 1,
            definition: gold.get(),
            count: GOLD_COUNT,
        }]
    } else {
        Vec::new()
    };
    assert_eq!(replay.entries, expected_entries);
    let mut bag = None;
    for chunk in chunks {
        read_inventory(&chunk, &mut bag)?;
    }
    assert_eq!(
        count(&bag.ok_or("replacement inventory snapshot")?, gold),
        u32::try_from(counts[0])?
    );
    assert_eq!(ledger(h, GOLD).await?, committed);
    assert_eq!(depot_capacity(h).await?, capacity_after);
    Ok(())
}

pub(super) async fn send(
    client: &mut DuplexStream,
    generation: u64,
    ordinal: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult {
    let frame = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id: ordinal,
            command_type: kind,
            payload,
        },
    )
    .map_err(debug)?;
    write_frame(client, &frame).await?;
    Ok(())
}

pub(super) async fn result(
    client: &mut DuplexStream,
    ordinal: u64,
) -> TestResult<(CommandStatus, Vec<u8>, u64)> {
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(reply.command_id, ordinal);
            return Ok((
                reply.status,
                reply.payload.to_vec(),
                envelope.server_sequence(),
            ));
        }
    }
}

fn read_inventory(chunk: &[u8], inventory: &mut Option<items::CharacterInventory>) -> TestResult {
    for domain in decode_snapshot_chunk(chunk).map_err(debug)?.1 {
        if domain.domain_id == items::STATE_DOMAIN_CHARACTER_INVENTORY {
            assert!(inventory.is_none());
            *inventory = Some(items::decode_character_inventory(domain.payload).map_err(debug)?);
        }
    }
    Ok(())
}

pub(super) async fn snapshot(
    client: &mut DuplexStream,
) -> TestResult<(items::CharacterInventory, u64)> {
    let mut inventory = None;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::SnapshotChunk => read_inventory(envelope.payload(), &mut inventory)?,
            MessageType::SnapshotCommit => {
                return Ok((
                    inventory.ok_or("wire inventory domain")?,
                    envelope.server_sequence(),
                ));
            }
            _ => {}
        }
    }
}

pub(super) fn count(
    inventory: &items::CharacterInventory,
    definition: std::num::NonZeroU32,
) -> u32 {
    inventory
        .entries
        .iter()
        .filter(|item| item.item_definition_ref == definition)
        .map(|item| item.count.get())
        .sum()
}

pub(super) async fn refused_resume(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    sequence: u64,
    nonce: u8,
    token: &str,
) -> TestResult {
    let frame = resume_frame(lost, sequence, token)?;
    let (mut server, _client) = tokio::io::duplex(1 << 20);
    let refused = tokio::time::timeout(
        DEADLINE,
        admit_frame(&mut server, &frame, owner, &RecoveryIdentifiers(nonce)),
    )
    .await?;
    assert!(
        matches!(refused, Err(ConnectionEnd::ResumeUnavailable)),
        "{refused:?}"
    );
    Ok(())
}

pub(super) fn resume_frame(
    lost: AdmittedSession,
    sequence: u64,
    token: &str,
) -> TestResult<Vec<u8>> {
    encode_client_resume(&ClientResumeValue {
        game_session_id: lost.game_session_id,
        reconnect_material: token.as_bytes(),
        last_applied_server_sequence: sequence,
        schema_revision: 1,
        client_build_id: "depot-e2e",
        supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
    })
    .map_err(debug)
}

#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
pub(super) struct ReconnectState {
    state: i16,
    attempt_count: i16,
    proposed_transport_reserved: bool,
    pub(super) loss_epoch: String,
    pub(super) deadline: i64,
    reservations: Vec<String>,
    grants: Vec<String>,
    attempts: Vec<String>,
}

impl ReconnectState {
    pub(super) fn summary(&self) -> (i16, i16, bool) {
        (
            self.state,
            self.attempt_count,
            self.proposed_transport_reserved,
        )
    }
}

pub(super) async fn reconnect_state(
    h: &Harness,
    session: AdmittedSession,
    nonce: u8,
) -> TestResult<ReconnectState> {
    Ok(sqlx::query_as(
        "SELECT session_state AS state, attempt_count, EXISTS(
            SELECT 1 FROM game_durability_transport_ref_reservations WHERE transport_ref=$2
         ) AS proposed_transport_reserved, control_loss_epoch::text AS loss_epoch,
         original_grace_deadline AS deadline,
         ARRAY(SELECT to_jsonb(r)::text FROM game_durability_transport_ref_reservations r
               ORDER BY transport_ref) AS reservations,
         ARRAY(SELECT to_jsonb(g)::text FROM game_durability_recovery_grant_consumptions g
               ORDER BY recovery_grant_nonce) AS grants,
         ARRAY(SELECT to_jsonb(a)::text FROM game_durability_reconnect_attempts a
               ORDER BY game_session_id,reconnect_attempt_ref) AS attempts
         FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid",
    )
    .bind(session.game_session_id.as_bytes().as_slice())
    .bind([nonce; 16].as_slice())
    .fetch_one(&h.pool)
    .await?)
}

pub(super) async fn depot_capacity(h: &Harness) -> TestResult<(i64, Vec<i64>)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_item_container_entries WHERE character_id=c),
                ARRAY(SELECT unnest(ARRAY[next_ordinal::bigint,committed::bigint])
                      FROM game_character_depot_box_counters WHERE character_id=c
                      ORDER BY town_id,box_number)
           FROM (SELECT encode($1,'hex')::uuid AS c) buyer",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn seed(h: &Harness, carried: bool) -> TestResult {
    super::item_look_fixtures::seed_character_backpack(
        h,
        41,
        180,
        &[(GOLD, i64::from(GOLD_COUNT))],
    )
    .await?;
    sqlx::query(
        "INSERT INTO game_character_equipment_state(character_id,revision)
        VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING",
    )
    .bind(id(41).as_slice())
    .execute(&h.pool)
    .await?;
    if !carried {
        let mut tx = h.pool.begin().await?;
        // Restore the same fixture stack to its alternate starting custody.
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let moved = sqlx::query(
            "WITH source AS (DELETE FROM game_item_container_entries
                 WHERE item_instance_id=encode($1,'hex')::uuid RETURNING *)
             INSERT INTO game_item_character_depot_locations(item_instance_id,world_id,character_id,town_id,box_number,ordinal)
             SELECT item_instance_id,world_id,character_id,16,1,1 FROM source"
        ).bind(id(181).as_slice()).execute(&mut *tx).await?;
        assert_eq!(moved.rows_affected(), 1);
        sqlx::query(
            "INSERT INTO game_character_depot_box_counters VALUES(encode($1,'hex')::uuid,16,1,2,1)",
        )
        .bind(id(41).as_slice())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Ledger {
    pub(super) counts: [i64; 3],
    locations: Vec<String>,
    pub(super) receipts: Vec<String>,
    lines: Vec<String>,
    pub(super) audit: Vec<String>,
}

pub(super) async fn ledger(h: &Harness, definition: &str) -> TestResult<Ledger> {
    type LedgerRow = (Vec<i64>, Vec<String>, Vec<String>, Vec<String>, Vec<String>);
    let (counts, locations, receipts, lines, audit): LedgerRow = sqlx::query_as(
        "WITH owner AS (SELECT encode($1,'hex')::uuid AS character_id),
         custody AS (
           SELECT 0 AS place, to_jsonb(l) AS location, i.* FROM game_item_container_slots l JOIN game_item_instances i USING(item_instance_id) JOIN owner USING(character_id)
           UNION ALL
           SELECT 1, to_jsonb(l), i.* FROM game_item_container_entries l JOIN game_item_instances i USING(item_instance_id) JOIN owner USING(character_id)
           UNION ALL
           SELECT 2, to_jsonb(l), i.* FROM game_item_character_depot_locations l JOIN game_item_instances i USING(item_instance_id) JOIN owner USING(character_id)
           UNION ALL
           SELECT 3, to_jsonb(l), i.* FROM game_item_character_inbox_locations l JOIN game_item_instances i USING(item_instance_id) JOIN owner USING(character_id)
         ), receipts AS (SELECT r.* FROM game_item_loop_move_receipts r JOIN owner USING(character_id))
         SELECT ARRAY(SELECT COALESCE(sum(quantity),0)::bigint FROM generate_series(1,3) p LEFT JOIN custody
                      ON place=p AND definition_production_key=$2 GROUP BY p ORDER BY p),
                ARRAY(SELECT to_jsonb(c)::text FROM custody c ORDER BY place,item_instance_id),
                ARRAY(SELECT to_jsonb(r)::text FROM receipts r ORDER BY transaction_id),
                ARRAY(SELECT to_jsonb(l)::text FROM game_item_loop_move_lines l
                      JOIN receipts r USING(transaction_id) ORDER BY l.transaction_id,l.line_ordinal),
                ARRAY(SELECT to_jsonb(a)::text FROM game_item_audit_outbox a ORDER BY event_id)"
    ).bind(id(41).as_slice()).bind(definition).fetch_one(&h.pool).await?;
    Ok(Ledger {
        counts: counts.try_into().map_err(|_| "three custody totals")?,
        locations,
        receipts,
        lines,
        audit,
    })
}

pub(super) fn assert_commit(before: &Ledger, after: &Ledger, counts: [i64; 3]) -> TestResult {
    assert_eq!(after.counts, counts);
    assert_eq!(
        before.counts.iter().sum::<i64>(),
        counts.iter().sum::<i64>()
    );
    assert_eq!(after.receipts.len(), before.receipts.len() + 1);
    assert!(
        before
            .receipts
            .iter()
            .all(|row| after.receipts.contains(row))
    );
    let receipt: serde_json::Value = serde_json::from_str(
        after
            .receipts
            .iter()
            .find(|row| !before.receipts.contains(row))
            .ok_or("new move receipt")?,
    )?;
    assert_eq!(receipt["operation"], 1, "the stack moves whole");
    assert_eq!(receipt["line_count"], 1);
    assert_eq!(after.lines.len(), before.lines.len() + 1);
    assert!(before.lines.iter().all(|row| after.lines.contains(row)));
    let line: serde_json::Value = serde_json::from_str(
        after
            .lines
            .iter()
            .find(|row| !before.lines.contains(row))
            .ok_or("new move item line")?,
    )?;
    assert_eq!(line["transaction_id"], receipt["transaction_id"]);
    assert_eq!(line["quantity_before"], counts.iter().sum::<i64>());
    assert_eq!(line["quantity_after"], line["quantity_before"]);

    // Loop moves express the value change in their receipt and item line. They
    // have no Type-2 item audit event, so the existing outbox must be identical.
    assert_eq!(after.audit, before.audit);
    Ok(())
}
