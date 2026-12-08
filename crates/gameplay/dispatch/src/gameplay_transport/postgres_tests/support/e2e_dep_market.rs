//! Market settlement and Inbox pickup across an authoritative Channel replacement.
use super::e2e_dep_wire_fixture::{
    DEADLINE, GOLD, GOLD_COUNT, Ledger, assert_commit, count, depot_capacity, ledger,
    reconnect_state, refused_resume, result, resume_frame, send, snapshot,
};
use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::{RecoveryIdentifiers, RecoverySource};
use super::{Dependencies, TestResult};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    connection::{
        AdmittedSession, ConnectionEnd, ControlLossResult, FreshAdmissionAuthority, IDLE_LIVENESS,
        admit_frame, serve_admitted,
    },
    tcp_tls::read_frame,
};
use oteryn_protocol_oteryn::{CommandStatus, MessageType, decode_wire_envelope, depot_search};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

const WARE_SOURCE_ID: u32 = 3028;
const WARE: &str = "oteryn:item.tibia.i3028";
const WARE_COUNT: u32 = 3;
const OFFER: u8 = 190;
const MARKET_CAPABILITIES: &[u32] = &[4, 6, 18, 37, 62, 63, 153];

pub(super) async fn market_restart(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    mut admitted: AdmittedSession,
    gold: std::num::NonZeroU32,
) -> TestResult {
    use crate::durability::runtime_scope_assignment::*;
    use crate::foundation::ChannelRuntimeV1;
    use oteryn_protocol_oteryn::{ClientBootstrapValue, encode_client_bootstrap, market};

    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("Market content")?;
    assert!(native.marketable_definition(WARE, "definition-r1"));
    let ware = native
        .item_index()
        .and_then(|index| index.definition_ref("Item", WARE, "definition-r1"))
        .ok_or("Market ware definition")?;
    seed_sell_offer(h).await?;
    let before = ledger(h, WARE).await?;
    assert_eq!(depot_capacity(h).await?, (1, vec![]));
    assert_eq!(market_capacity(h).await?, (0, 1, 0, 0, 1, 1, 1, 3));
    assert!(settlement_value(h).await?.is_empty());
    assert_eq!(seller_value(h).await?, (0, 0, 0));
    let gold_before = ledger(h, GOLD).await?.counts;
    assert_eq!(gold_before, [23, 0, 0]);
    assert_eq!(before.counts, [0, 0, 0]);
    assert_eq!(market_rows(h).await?, (100, 1, 0, 0, 0));
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), MARKET_CAPABILITIES)
            .ok_or("Market and Inbox capabilities")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(depot_search::CAPABILITY_DEPOT_SEARCH_V1)
    );
    let payload = market::encode_request(market::MarketRequest {
        action: 8,
        definition: 0,
        offer: id(OFFER),
        amount: WARE_COUNT,
        price: 0,
        anonymous: false,
        page: 0,
    })
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
    let driving = async {
        let (inventory, _) = snapshot(&mut client).await?;
        assert_eq!(count(&inventory, gold), GOLD_COUNT);
        assert_eq!(count(&inventory, ware), 0);
        let ordinal = admitted.continuity.next_command_id;
        send(
            &mut client,
            admitted.continuity.connection_generation,
            ordinal,
            market::COMMAND_TYPE_MARKET,
            &payload,
        )
        .await?;
        let (status, reply, _) = result(&mut client, ordinal).await?;
        assert_eq!(status, CommandStatus::Accepted);
        let settled = market::decode_reply(&reply).map_err(debug)?;
        assert_eq!(
            (settled.action, settled.code, settled.offer),
            (8, 1, id(OFFER))
        );
        assert_eq!(market_rows(h).await?, (85, 0, 1, 3, 1));
        assert_eq!(depot_capacity(h).await?, (1, vec![]));
        assert_eq!(market_capacity(h).await?, (1, 2, 0, 0, 0, 0, 2, 0));
        assert_eq!(seller_value(h).await?, (15, 0, 0));
        assert_eq!(ledger(h, GOLD).await?.counts, gold_before);
        let value = settlement_value(h).await?;
        assert_eq!(value, vec![(15, 100, 85), (15, 0, 15)]);
        let committed = ledger(h, WARE).await?;
        send(
            &mut client,
            admitted.continuity.connection_generation,
            ordinal,
            market::COMMAND_TYPE_MARKET,
            &payload,
        )
        .await?;
        let (status, repeated, sequence) = result(&mut client, ordinal).await?;
        assert_eq!(status, CommandStatus::DuplicateReplay);
        assert_eq!(repeated, reply);
        assert_eq!(settlement_value(h).await?, value);
        assert_eq!(market_rows(h).await?, (85, 0, 1, 3, 1));
        assert_eq!(depot_capacity(h).await?, (1, vec![]));
        assert_eq!(market_capacity(h).await?, (1, 2, 0, 0, 0, 0, 2, 0));
        assert_eq!(seller_value(h).await?, (15, 0, 0));
        assert_eq!(ledger(h, GOLD).await?.counts, gold_before);
        assert_eq!(ledger(h, WARE).await?, committed);
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(sequence)
    };
    let (end, sequence) =
        tokio::time::timeout(DEADLINE, async { tokio::join!(serving, driving) }).await?;
    let sequence = sequence?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("Market delivery stream ended with {end:?}").into());
    };
    let delivered = ledger(h, WARE).await?;
    assert_eq!(delivered.counts, [0, 0, 3]);
    assert_eq!(
        delivered.audit, before.audit,
        "Market settlement has its own durable item lines"
    );
    assert_eq!(delivered.receipts, before.receipts);
    assert_market_delivered(h).await?;
    assert_eq!(ledger(h, GOLD).await?.counts, gold_before);
    eprintln!("MARKET_DELIVERED_PG inbox_units={WARE_COUNT} buyer_balance=85");
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );

    // The signed continuity succeeds on the original incarnation before the assignment changes.
    let token = RecoverySource::token(90)?;
    let (mut resume_server, mut resume_client) = tokio::io::duplex(1 << 20);
    let signed = resume_frame(lost, sequence, &token)?;
    let serving = async {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };

        let commit_checked = Arc::new(AtomicBool::new(false));
        let observed = Arc::clone(&commit_checked);
        let resumed = crate::gameplay_transport::resume::COMMIT_CAPABILITY_TEST_HOOK
            .scope(
                Arc::new(move || {
                    observed.store(true, Ordering::Relaxed);
                    true
                }),
                admit_frame(&mut resume_server, &signed, owner, &RecoveryIdentifiers(90)),
            )
            .await;
        assert!(
            resumed.is_ok(),
            "signed Market continuity on the original scope must commit: {resumed:?}"
        );
        assert!(commit_checked.load(Ordering::Relaxed));
        let resumed = resumed.map_err(debug)?;
        assert_eq!(resumed.game_session_id, lost.game_session_id);
        assert_eq!(
            resumed.continuity.connection_generation,
            lost.continuity.connection_generation + 1
        );
        Ok::<_, Box<dyn std::error::Error>>(
            serve_admitted(&mut resume_server, resumed, owner, IDLE_LIVENESS).await,
        )
    };
    let driving = async {
        let accepted = read_frame(&mut resume_client).await?;
        assert_eq!(
            decode_wire_envelope(&accepted)
                .map_err(debug)?
                .message_type(),
            MessageType::ServerResumeAccepted
        );
        let (inventory, sequence) = snapshot(&mut resume_client).await?;
        assert_eq!(count(&inventory, gold), GOLD_COUNT);
        assert_eq!(
            count(&inventory, ware),
            0,
            "delivered ware remains in the Inbox"
        );
        resume_client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(sequence)
    };
    let (end, sequence) =
        tokio::time::timeout(DEADLINE, async { tokio::try_join!(serving, driving) }).await??;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("original incarnation resume ended with {end:?}").into());
    };
    assert_eq!(ledger(h, WARE).await?, delivered);
    assert_market_delivered(h).await?;
    assert_eq!(ledger(h, GOLD).await?.counts, gold_before);
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );

    let original = reconnect_state(h, lost, 91).await?;
    assert!(original.deadline > 0);
    assert!(!original.summary().2);
    let scope = lost.item_fence.ok_or("original item fence")?.runtime_scope;
    let node = super::fixture::registered_node(&h.root, 2).await?;
    assert_ne!(node.fact(), h.node.fact());
    sqlx::query(
        "INSERT INTO game_control_scope_grants VALUES
        (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,2)",
    )
    .bind(owner.world_id.as_bytes().as_slice())
    .bind(owner.channel_id.as_bytes().as_slice())
    .execute(&h.pool)
    .await?;
    let reset = seal_restart(h, owner, &deps.room).await?;
    let predecessor = h
        .root
        .read_runtime_scope_predecessor(scope)
        .await
        .map_err(debug)?
        .ok_or("live assignment")?;
    let writer = RuntimeScopeAssignmentWriter::open(h.root.clone(), "sequencer-writer")
        .await
        .map_err(debug)?;
    let assignment = writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([62; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Replace {
                scope,
                predecessor,
                target: node.fact(),
            },
        })
        .await
        .map_err(debug)?;
    let AssignmentOutcome::Committed(moved) = assignment else {
        return Err(format!("scope reassignment: {assignment:?}").into());
    };
    let generation = moved.assignment.ownership_generation;
    assert_eq!(generation, 2);
    let reassigned = reconnect_state(h, lost, 91).await?;
    assert_eq!(
        (&reassigned.loss_epoch, reassigned.deadline),
        (&original.loss_epoch, original.deadline),
        "reassignment changed the original loss epoch or grace deadline"
    );
    h.root
        .revoke_node_registration(h.node.fact())
        .await
        .map_err(debug)?;
    h.root.claim_native_admission_source_custody(&node).await?;
    let pin = deps.runtime.lock().await.content_pin().clone();
    let mut restarted_deps =
        Dependencies::with_content(pin.clone(), deps.room.clone(), deps.spells.clone())?;
    restarted_deps.runtime = tokio::sync::Mutex::new(
        ChannelRuntimeV1::from_committed_scope_assignment(
            scope,
            node.fact().node_id(),
            node.fact().registration_revision(),
            generation,
            moved.assignment.source_revision,
            &moved.assignment.decision_identity,
            2,
            pin,
        )
        .map_err(debug)?,
    );
    let scope_generation =
        crate::foundation::ScopeOwnershipGeneration::new(generation).map_err(debug)?;
    let door_content =
        crate::world_runtime::ReferenceContentGeneration::from_content(restarted_deps.room.door())
            .map_err(debug)?;
    let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
        scope,
        scope_generation,
        door_content,
    );
    restarted_deps.door = tokio::sync::Mutex::new(
        crate::world_runtime::bind_native_entry_door(
            restarted_deps.room.door(),
            &door_fence,
            scope,
            scope_generation,
        )
        .map_err(debug)?,
    );
    let mut restarted = restarted_deps.owner_from(&h.root, &node, owner.character);
    restarted.active_generation = owner.active_generation;
    restarted.movement_cells = owner.movement_cells.clone();
    restarted.evidence = owner.evidence;
    restarted.required_capabilities =
        crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
            &[
                oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
                oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
                oteryn_protocol_oteryn::capability_tables::CAPABILITY_WORLD_SPATIAL_FIELDS,
            ],
            scope,
            generation,
            "policy-1",
            restarted.offered_capabilities(),
        )
        .map_err(debug)?;
    let reconnect_before = reconnect_state(h, lost, 91).await?;
    assert!(!reconnect_before.summary().2);
    assert_eq!(
        (&reconnect_before.loss_epoch, reconnect_before.deadline),
        (&original.loss_epoch, original.deadline)
    );
    refused_resume(&restarted, lost, sequence, 91, &RecoverySource::token(91)?).await?;
    assert_eq!(reconnect_state(h, lost, 91).await?, reconnect_before);
    assert_eq!(ledger(h, WARE).await?, delivered);
    assert_market_delivered(h).await?;
    assert_eq!(ledger(h, GOLD).await?.counts, gold_before);

    eprintln!(
        "MARKET_RESTART_FENCED_RESUME scope_generation={generation} reconnect={:?} loss_epoch={} deadline={}",
        reconnect_before.summary(),
        original.loss_epoch,
        original.deadline
    );

    // The restart's production drain retires crash-left claims after their original
    // grace. The scenario never sends a release for the predecessor session.
    let mut readiness = tokio::time::interval(Duration::from_millis(250));
    let grace = Duration::from_secs(u64::try_from(
        crate::gameplay_transport::SAME_SESSION_GRACE_SECONDS,
    )?);
    let epoch = tokio::time::timeout(grace + DEADLINE, async {
        loop {
            readiness.tick().await;
            let (_, now) = super::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(lost.game_session_id)
                .await?;
            if now > original.deadline
                && let Some(epoch) = h
                    .root
                    .finish_world_reset(owner.character, &node, &reset, &deps.room, &deps.room)
                    .await
                    .map_err(debug)?
            {
                return Ok::<_, Box<dyn std::error::Error>>(epoch);
            }
        }
    })
    .await??;
    assert_eq!(epoch, 1);
    assert_eq!(
        reconnect_state(h, lost, 91).await?.summary(),
        (3, reconnect_before.summary().1, false)
    );
    assert_eq!(ledger(h, WARE).await?, delivered);
    assert_market_delivered(h).await?;
    super::source_boss_handoff_fixtures::publish_source_boss_successor_readiness(h, &node, &moved)
        .await?;

    let mut supported = restarted.required_capabilities.effective().to_vec();
    supported.extend_from_slice(MARKET_CAPABILITIES);
    supported.sort_unstable();
    supported.dedup();
    let grant = RecoverySource::fresh_token_for_generation(93, id(40), id(41), generation)?;
    let login = encode_client_bootstrap(&ClientBootstrapValue {
        schema_revision: 1,
        character_id: crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
        admission_material: grant.as_bytes(),
        client_build_id: "depot-e2e",
        supported_capabilities: &supported,
    })
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let fresh = admit_frame(
            &mut server,
            &login,
            &restarted,
            &crate::gameplay_transport::SecureIdentifiers,
        )
        .await
        .map_err(|error| format!("fresh login after scope fencing: {error:?}"))?;
        assert_ne!(fresh.game_session_id, lost.game_session_id);
        assert_eq!(
            fresh
                .item_fence
                .ok_or("fresh fence")?
                .scope_ownership_generation,
            scope_generation
        );
        let end = serve_admitted(&mut server, fresh, &restarted, IDLE_LIVENESS).await;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let driving = async {
        let accepted = read_frame(&mut client).await?;
        let accepted = decode_wire_envelope(&accepted).map_err(debug)?;
        assert_eq!(accepted.message_type(), MessageType::ServerAccepted);
        let accepted =
            oteryn_protocol_oteryn::decode_server_accepted(accepted.payload()).map_err(debug)?;
        assert_ne!(accepted.game_session_id, lost.game_session_id);
        assert!(
            accepted
                .selected_capabilities
                .contains(&depot_search::CAPABILITY_DEPOT_SEARCH_V1)
        );
        let (inventory, _) = snapshot(&mut client).await?;
        assert_eq!(count(&inventory, gold), GOLD_COUNT);
        assert_eq!(count(&inventory, ware), 0);
        assert_eq!(ledger(h, WARE).await?, delivered);
        assert_market_delivered(h).await?;
        assert_eq!(ledger(h, GOLD).await?.counts, gold_before);
        pickup_inbox(
            h,
            &mut client,
            accepted.connection_generation,
            accepted.next_command_id,
            &delivered,
        )
        .await?;
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    tokio::time::timeout(DEADLINE, async { tokio::try_join!(serving, driving) }).await??;
    let picked_up = ledger(h, WARE).await?;
    assert_eq!(settlement_value(h).await?, vec![(15, 100, 85), (15, 0, 15)]);
    assert_eq!(depot_capacity(h).await?, (2, vec![]));
    assert_market_after_pickup(h).await?;
    assert_commit(&delivered, &picked_up, [3, 0, 0])?;
    assert_eq!(market_rows(h).await?, (85, 0, 1, 3, 1));
    assert_eq!(ledger(h, GOLD).await?.counts, gold_before);
    Ok(())
}

async fn seal_restart(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    room: &crate::content::QualifiedNativeEntryRoom,
) -> TestResult<crate::durability::world_reset::RetiringWorldReset> {
    let server = room.compiled().server_digest();
    let client = room.compiled().client_digest();
    let frame = room.frame_binding().digest();
    let map = room.movement_cells().scope().map_revision.as_str();
    assert!(sqlx::query_scalar::<_, bool>(
        "SELECT game_world_reset_initialize(encode($1,'hex')::uuid,$2,$3,$2,$4,$5,'TIBIA_SERVER_SAVE_BERLIN_06',1)"
    ).bind(owner.world_id.as_bytes().as_slice()).bind(server.as_slice()).bind(map)
        .bind(client.as_slice()).bind(frame.as_slice()).fetch_one(&h.pool).await?);
    assert!(
        sqlx::query_scalar::<_, bool>(
            "SELECT game_world_reset_publish(encode($1,'hex')::uuid,0,$2,$3,$2,$4,$5,'[]'::jsonb,1)"
        )
        .bind(owner.world_id.as_bytes().as_slice())
        .bind(server.as_slice())
        .bind(map)
        .bind(client.as_slice())
        .bind(frame.as_slice())
        .fetch_one(&h.pool)
        .await?
    );
    h.root
        .retiring_world_reset(owner.world_id)
        .await?
        .ok_or_else(|| "sealed restart".into())
}

async fn pickup_inbox(
    h: &Harness,
    client: &mut DuplexStream,
    generation: u64,
    ordinal: u64,
    delivered: &Ledger,
) -> TestResult {
    use depot_search::{COMMAND_TYPE_DEPOT_SEARCH, Outcome, Request, decode_reply, encode_request};
    let search = encode_request(Request::Search {
        client_id: WARE_SOURCE_ID,
    })
    .map_err(debug)?;
    send(
        client,
        generation,
        ordinal,
        COMMAND_TYPE_DEPOT_SEARCH,
        &search,
    )
    .await?;
    let (status, reply, _) = result(client, ordinal).await?;
    assert_eq!(status, CommandStatus::Accepted);
    let found = decode_reply(&reply).map_err(debug)?;
    assert_eq!(found.outcome, Outcome::Found);
    assert_eq!(found.results.len(), 1);
    let row = &found.results[0];
    assert_eq!(
        (row.client_id, row.depot, row.stash, row.inbox),
        (WARE_SOURCE_ID, 0, 0, WARE_COUNT)
    );

    let ordinal = ordinal + 1;
    let wire = encode_request(Request::Retrieve {
        client_id: WARE_SOURCE_ID,
        all: true,
    })
    .map_err(debug)?;
    send(
        client,
        generation,
        ordinal,
        COMMAND_TYPE_DEPOT_SEARCH,
        &wire,
    )
    .await?;
    let (status, reply, _) = result(client, ordinal).await?;
    assert_eq!(status, CommandStatus::Accepted);
    let moved = decode_reply(&reply).map_err(debug)?;
    assert_eq!(
        (moved.outcome, moved.retrieved),
        (Outcome::Retrieved, WARE_COUNT)
    );
    let committed = ledger(h, WARE).await?;
    assert_market_after_pickup(h).await?;
    assert_commit(delivered, &committed, [3, 0, 0])?;
    send(
        client,
        generation,
        ordinal,
        COMMAND_TYPE_DEPOT_SEARCH,
        &wire,
    )
    .await?;
    let (status, duplicate, _) = result(client, ordinal).await?;
    assert_eq!(status, CommandStatus::DuplicateReplay);
    assert_eq!(duplicate, reply);
    assert_eq!(ledger(h, WARE).await?, committed);
    assert_market_after_pickup(h).await?;
    Ok(())
}

async fn assert_market_delivered(h: &Harness) -> TestResult {
    assert_eq!(depot_capacity(h).await?, (1, vec![]));
    assert_eq!(market_capacity(h).await?, (1, 2, 0, 0, 0, 0, 2, 0));
    assert_eq!(market_rows(h).await?, (85, 0, 1, 3, 1));
    assert_eq!(seller_value(h).await?, (15, 0, 0));
    assert_eq!(settlement_value(h).await?, vec![(15, 100, 85), (15, 0, 15)]);
    Ok(())
}

async fn seller_value(h: &Harness) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT coalesce(b.balance,0),o.escrow_gold::bigint,o.held_credit_gold::bigint
         FROM game_market_offers o LEFT JOIN game_account_bank_balances b
         ON b.account_id=o.account_id AND b.world_id=o.world_id
         WHERE o.offer_id=encode($1,'hex')::uuid",
    )
    .bind(id(OFFER).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn assert_market_after_pickup(h: &Harness) -> TestResult {
    assert_eq!(depot_capacity(h).await?, (2, vec![]));
    assert_eq!(market_capacity(h).await?, (0, 2, 0, 0, 0, 0, 2, 0));
    assert_eq!(seller_value(h).await?, (15, 0, 0));
    assert_eq!(market_rows(h).await?, (85, 0, 1, 3, 1));
    assert_eq!(settlement_value(h).await?, vec![(15, 100, 85), (15, 0, 15)]);
    Ok(())
}

async fn settlement_value(h: &Harness) -> TestResult<Vec<(i64, i64, i64)>> {
    Ok(sqlx::query_as(
        "SELECT amount,balance_before,balance_after FROM game_account_bank_entries e
         JOIN game_market_settlements s ON e.market_transaction_id=s.transaction_id
         WHERE s.offer_id=encode($1,'hex')::uuid ORDER BY e.market_kind",
    )
    .bind(id(OFFER).as_slice())
    .fetch_all(&h.pool)
    .await?)
}

type MarketCapacity = (i64, i64, i64, i64, i64, i32, i16, i32);

async fn market_capacity(h: &Harness) -> TestResult<MarketCapacity> {
    Ok(sqlx::query_as(
        "SELECT coalesce(b.committed,0)::bigint, coalesce(b.next_ordinal,1)::bigint,
                coalesce(b.market_reserved,0), coalesce(s.committed,0)::bigint,
                s.market_reserved, o.inbox_reservation, o.state, o.remaining
         FROM game_market_offers o
         JOIN game_character_inbox_counters s ON s.character_id=o.character_id
         LEFT JOIN game_character_inbox_counters b ON b.character_id=encode($2,'hex')::uuid
         WHERE o.offer_id=encode($1,'hex')::uuid",
    )
    .bind(id(OFFER).as_slice())
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn market_rows(h: &Harness) -> TestResult<(i64, i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT balance FROM game_account_bank_balances WHERE account_id=encode($1,'hex')::uuid),
                (SELECT count(*) FROM game_item_market_escrow_locations WHERE offer_id=encode($2,'hex')::uuid),
                count(*), coalesce(sum(moved_units),0)::bigint,
                count(*) FILTER(WHERE e.transaction_id IS NOT NULL)
                FROM game_market_settlements s LEFT JOIN game_market_event_outbox e USING(transaction_id)
                WHERE offer_id=encode($2,'hex')::uuid"
    ).bind(id(40).as_slice()).bind(id(OFFER).as_slice()).fetch_one(&h.pool).await?)
}

async fn seed_sell_offer(h: &Harness) -> TestResult {
    use crate::durability::guild_chat_fixture::historical_character;

    historical_character(
        &h.pool,
        90,
        crate::domain::CharacterId::from_bytes(id(191)).map_err(debug)?,
        id(192),
        id(42),
        "Depot Seller",
    )
    .await?;
    let mut tx = h.pool.begin().await?;
    // Restore historical custody and its Bank seed, then let Market produce all settlement rows.
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_account_bank_operations
        (operation_occurrence_id,transaction_id,event_id,kind,request_binding,acting_character_id,
         account_id,world_id,channel_id,runtime_scope_ownership_generation,amount,outcome,occurred_at,
         envelope_sha256,committed_at,planned_platinum_item_instance_id,planned_gold_item_instance_id,
         backpack_item_instance_id)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,sha256('seed'),
         encode($4,'hex')::uuid,encode($5,'hex')::uuid,encode($6,'hex')::uuid,encode($7,'hex')::uuid,
         1,100,0,1,sha256('seed'),0,encode($8,'hex')::uuid,encode($9,'hex')::uuid,encode($10,'hex')::uuid)")
        .bind(id(196).as_slice()).bind(id(195).as_slice()).bind(id(197).as_slice()).bind(id(41).as_slice())
        .bind(id(40).as_slice()).bind(id(42).as_slice()).bind(id(43).as_slice()).bind(id(198).as_slice())
        .bind(id(199).as_slice()).bind(id(180).as_slice()).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_account_bank_balances(account_id,world_id,balance,last_entry_id)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,100,encode($3,'hex')::uuid)",
    )
    .bind(id(40).as_slice())
    .bind(id(42).as_slice())
    .bind(id(194).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_account_bank_entries(entry_id,transaction_id,account_id,world_id,kind,amount,balance_before,balance_after,acting_character_id)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,100,0,100,encode($5,'hex')::uuid)")
        .bind(id(194).as_slice()).bind(id(195).as_slice()).bind(id(40).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_market_books VALUES(encode($1,'hex')::uuid,$2)")
        .bind(id(42).as_slice())
        .bind(WARE)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_market_offers
        (offer_id,world_id,definition_key,definition_revision,side,account_id,character_id,piece_price,amount,remaining,created_at_us,expires_at_us,state,escrow_gold,held_credit_gold,inbox_reservation)
        SELECT encode($1,'hex')::uuid,world_id,$2,'definition-r1',2,account_id,character_id,5,3,3,
           n,n+$4,1,0,0,1 FROM game_character_roots CROSS JOIN
           (SELECT floor(extract(epoch FROM clock_timestamp())*1000000)::bigint n) clock
         WHERE character_id=encode($3,'hex')::uuid")
        .bind(id(OFFER).as_slice()).bind(WARE).bind(id(191).as_slice()).bind(crate::durability::market::LIFETIME_US).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_character_inbox_counters(character_id,market_reserved)
        VALUES(encode($1,'hex')::uuid,1) ON CONFLICT(character_id) DO UPDATE SET market_reserved=1",
    )
    .bind(id(191).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_item_instances
        (item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',3,1,encode($1,'hex')::uuid)")
        .bind(id(193).as_slice()).bind(id(42).as_slice()).bind(WARE).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_item_market_escrow_locations VALUES
        (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1)",
    )
    .bind(id(193).as_slice())
    .bind(id(42).as_slice())
    .bind(id(OFFER).as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}
