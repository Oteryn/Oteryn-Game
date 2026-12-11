use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use oteryn_protocol_oteryn::{
    ClientBootstrapValue, ClientCommandValue, CommandStatus, MessageType, decode_command_result,
    decode_server_accepted, decode_snapshot_chunk, decode_state_delta, decode_wire_envelope,
    encode_client_bootstrap, encode_client_command,
    item_view::{STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory},
    npc_service::{self as wire, NpcIntentDisposition, NpcTradeIntent, NpcTradeSide},
    recovery::{ClientResumeValue, encode_client_resume},
    world_spatial_entities::EntityRef,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

use super::{
    Dependencies, TestResult, antidup,
    e2e_shop_restart::{
        drain_retired_holder, publish_ready, replace_scope, replacement_capabilities, reset_content,
    },
    e2e_shop_rows as rows,
    fixture::{self, Harness, debug, id},
    house_transfer_fixtures::{RecoverySource, prepare_owned_session},
    item_look_fixtures::seed_main_backpack,
    item_mutation_receipt::resume_replay_command_with_snapshot,
    kill_reward_e2e_fixtures::scenario_thread,
    maintain_ready,
};
use crate::{
    content::{
        ProjectV2DefinitionRef, ProjectV2Family, ProjectV2ServiceOffer,
        ProjectV2ServiceOfferDirection, item_ref::ItemDefinitionIndex,
    },
    durability::{
        fresh_admission::FreshAdmissionStore,
        npc_trade::with_lost_npc_trade_ack,
        runtime_scope_assignment::{NodeIncarnationProof, RuntimeScopeAssignment},
    },
    foundation::{
        AuthenticatedTransportRefV1, ChannelContentPin, ChannelRuntimeV1, CharacterId, CommandId,
        CommandRef, GameSessionId, GameSessionState, RuntimeScopeRefV1,
    },
    gameplay_transport::{
        ComposedFreshAdmission,
        capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
        connection::{
            AdmittedSession, ConnectionEnd, ConnectionIdentifiers, ControlLossResult,
            FirstEntryOutcome, IDLE_LIVENESS, admit_frame, serve_admitted,
        },
        item_fence_of,
        item_ref_admission::pinned_index,
        npc_talk::{NpcTalkBook, NpcTalkEntry},
        tcp_tls::{read_frame, write_frame},
    },
};

const NPC: &str = "oteryn:npc.alice";
const GOLD: &str = "oteryn:item.tibia.i3031";
const MEAT: &str = "oteryn:item.tibia.i3577";
const PLATE: &str = "oteryn:item.tibia.i3357";
const PRICE: u32 = 7;
const QUANTITY: u32 = 2;
const RESTART_NONCE: u8 = 81;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Recovery {
    Live,
    Restart,
    Refuse,
}

#[test]
fn buy_lost_ack_signed_replay() -> TestResult {
    run(
        "buy_lost_ack_signed_replay",
        NpcTradeSide::Buy,
        Recovery::Live,
    )
}

#[test]
fn sell_lost_ack_signed_replay() -> TestResult {
    run(
        "sell_lost_ack_signed_replay",
        NpcTradeSide::Sell,
        Recovery::Live,
    )
}

#[test]
fn buy_lost_ack_resume_refused_then_fresh_login_after_restart() -> TestResult {
    run(
        "buy_lost_ack_resume_refused_then_fresh_login_after_restart",
        NpcTradeSide::Buy,
        Recovery::Restart,
    )
}

#[test]
fn sell_lost_ack_resume_refused_then_fresh_login_after_restart() -> TestResult {
    run(
        "sell_lost_ack_resume_refused_then_fresh_login_after_restart",
        NpcTradeSide::Sell,
        Recovery::Restart,
    )
}

#[test]
fn capacity_rejection_leaves_backpack_and_receipts_untouched() -> TestResult {
    run(
        "capacity_rejection_leaves_backpack_and_receipts_untouched",
        NpcTradeSide::Buy,
        Recovery::Refuse,
    )
}

fn run(name: &'static str, side: NpcTradeSide, recovery: Recovery) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run(name, move || {
        fixture::run(async move |admin| {
            let start = Instant::now();
            eprintln!("e2e_shop {name} start elapsed_ms=0");
            let result = tokio::time::timeout(Duration::from_secs(180), async {
                let h = Harness::create_with_admission_seed(admin, "e2e_shop", true, false).await?;
                let outcome = scenario(&h, side, recovery).await;
                let cleanup = h.cleanup().await;
                outcome.and(cleanup)
            })
            .await;
            eprintln!(
                "e2e_shop {name} end elapsed_ms={} passed={}",
                start.elapsed().as_millis(),
                matches!(result, Ok(Ok(()))),
            );
            result?
        })
    })
}

async fn scenario(h: &Harness, side: NpcTradeSide, recovery: Recovery) -> TestResult {
    let source = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let item = if recovery == Recovery::Refuse {
        PLATE
    } else {
        MEAT
    };
    if recovery == Recovery::Refuse {
        // At level one, the fourth plate fits and the fifth exceeds carry weight.
        seed_main_backpack(h, &[(GOLD, 60), (PLATE, 1), (PLATE, 1), (PLATE, 1)]).await?;
        rows::set_level_one(&h.pool).await?;
    } else {
        seed_main_backpack(h, &[(GOLD, 60), (MEAT, 5)]).await?;
    }

    let before = rows::value(&h.pool, item).await?;
    assert!(rows::audit_outbox(&h.pool).await?.is_empty());
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (content, pin) = if recovery == Recovery::Restart {
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?
    } else {
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None)
    };
    let channel_pin = |sequence| super::e2e_shop_restart::channel_pin(&pin, sequence);
    let deps = Dependencies::with_content(
        channel_pin(pin.activation_sequence()),
        pin.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let active = content.active().ok_or("active shop content")?;
    if recovery == Recovery::Restart {
        // Fresh entry initializes equipment against the durable content activation.
        let native = active.native_gameplay().ok_or("native shop content")?;
        let channel = deps.admitted.channel_id;
        sqlx::query(
            "INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)",
        )
        .bind(world.as_bytes().as_slice())
        .bind(channel.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
        sqlx::query(
            "SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,NULL,$4,$5,$6)",
        )
        .bind(world.as_bytes().as_slice())
        .bind(channel.as_bytes().as_slice())
        .bind(pin.activation_sequence().to_string())
        .bind(native.source_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice())
        .bind(pin.frame_binding().digest().as_slice())
        .execute(&h.pool)
        .await?;
    }
    let mut owner = deps.owner(h, &authority);
    owner.evidence = &source.evidence;
    owner.active_generation = Some(active);
    deps.initialize(&owner).await;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;

    let mut admitted = deps.admitted;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    admitted.item_fence =
        item_fence_of(store.current_session_at(admitted.game_session_id).await?.0);
    deps.bind_lease(admitted.item_fence.ok_or("item fence")?).await?;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[4, 6, wire::CAPABILITY_NPC_SERVICE_V1],
    )
    .ok_or("NPC service capability selection")?;
    // The placement helper also attempts to install a talk book. The first
    // installation wins, so publish the controlled quote before placing Alice.
    owner
        .states
        .chat
        .install_npc_talk(Arc::new(NpcTalkBook::default().with(
            NPC,
            NpcTalkEntry::new("Alice", Some("Alice trades.")).with_offers(vec![
                ProjectV2ServiceOffer {
                    item: ProjectV2DefinitionRef {
                        family: ProjectV2Family::Item,
                        key: item.into(),
                        revision: "definition-r1".into(),
                    },
                    direction: match side {
                        NpcTradeSide::Buy => ProjectV2ServiceOfferDirection::SellToPlayer,
                        NpcTradeSide::Sell => ProjectV2ServiceOfferDirection::BuyFromPlayer,
                    },
                    unit_price: u64::from(PRICE),
                    currency: None,
                    count: None,
                    sub_type: None,
                    parity_pending: false,
                },
            ]),
        )));

    let [npc] = super::classic_quests_fixtures::install(&owner, &admitted, [NPC]).await?;

    let ordinal = admitted.continuity.next_command_id + 2;
    let (lost, payload, last_sequence) =
        first_stream(&owner, admitted, npc, side, recovery, &h.pool).await?;
    if recovery == Recovery::Refuse {
        return Ok(());
    }

    let reference = CommandRef::new(
        admitted.game_session_id,
        CommandId::new(ordinal).map_err(debug)?,
    );
    let settled = rows::value(&h.pool, item).await?;
    let receipts = rows::receipts(&h.pool, reference).await?;
    let committed_audit = rows::assert_trade_audit(&h.pool, reference).await?;
    let (side_tag, direction) = match side {
        NpcTradeSide::Buy => (1, 1),
        NpcTradeSide::Sell => (2, -1),
    };
    let units = i64::from(QUANTITY);
    let gold = units * i64::from(PRICE);
    assert_eq!(
        receipts,
        [(side_tag, units, i64::from(PRICE), gold, 0, NPC.into())]
    );
    assert_eq!(
        settled.backpack,
        (
            before.backpack.0 - direction * gold,
            before.backpack.1 + direction * units
        )
    );
    assert_eq!(settled.receipt_count, before.receipt_count + 1);
    assert_eq!(
        settled.conserved, before.conserved,
        "world holdings plus NPC mint/burn entries"
    );
    let committed_inventory = antidup::totals(&h.pool).await?;

    assert!(
        owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );
    maintain_ready(owner.root).await?;
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let (published, _) = store.current_session_at(lost.game_session_id).await?;
    assert_eq!(published.session_state(), GameSessionState::Reconnectable);
    assert!(published.current_control_loss_epoch().is_some());
    assert!(published.current_original_grace_deadline().is_some());
    assert!(published.current_transport().is_none());

    if recovery == Recovery::Live {
        let (_, replay, chunks) = resume_replay_command_with_snapshot(
            &owner,
            lost,
            reference,
            wire::COMMAND_TYPE_NPC_TRADE_INTENT,
            &payload,
            last_sequence,
        )
        .await?;
        assert_eq!(replay, [0x08, 0x01]);
        let index = pinned_index(&*owner.runtime.lock().await, owner.active_generation)
            .ok_or("pinned item definitions")?;
        assert_eq!(
            snapshot_backpack(index, &chunks)?,
            settled.backpack,
            "replacement client must see the settled trade"
        );
    } else {
        reject_bad_signature(&owner, lost, reference, last_sequence).await?;
        assert!(
            store
                .recovery_runtime_publication(lost.game_session_id)
                .await?
                .is_some()
        );
        let successor = fixture::registered_node(&h.root, 2).await?;
        assert_ne!(successor.fact(), owner.holder.fact());
        let scope = RuntimeScopeRefV1::channel(owner.world_id, owner.channel_id);
        let moved = replace_scope(h, scope, &successor).await?;
        publish_ready(h, &successor, &moved).await?;
        super::e2e_shop_restart::replace_source_custody(h, &successor).await?;
        let runtime = replacement_runtime(
            &successor,
            &moved.assignment,
            channel_pin(pin.activation_sequence()),
        )?;
        let mut restarted = deps.owner_from(&h.root, &successor, &authority);
        restarted.runtime = (&runtime).into();
        restarted.evidence = &source.evidence;
        restarted.active_generation = Some(active);
        restarted.required_capabilities = replacement_capabilities(&moved.assignment)?;

        let committed_rows = rows::trade_effects(&h.pool).await?;
        let deadline = published
            .current_original_grace_deadline()
            .ok_or("published grace deadline")?;
        let (_, now) = store.current_session_at(lost.game_session_id).await?;
        assert!(
            now < deadline,
            "restart must reach resume before grace expiry"
        );
        let before_attempt =
            rows::reconnect_attempt(&h.pool, lost.game_session_id, [RESTART_NONCE; 16]).await?;
        assert_eq!(before_attempt, (None, 0, false));
        refuse_resume_after_restart(&restarted, lost, last_sequence).await?;
        assert_eq!(
            rows::reconnect_attempt(&h.pool, lost.game_session_id, [RESTART_NONCE; 16]).await?,
            before_attempt,
            "restart refusal must not reserve a reconnect transport or spend an attempt"
        );
        assert_eq!(
            rows::audit_outbox(&h.pool).await?,
            committed_audit,
            "restart refusal changed the audit outbox"
        );
        assert!(
            store
                .recovery_runtime_publication(lost.game_session_id)
                .await?
                .is_none(),
            "replacement scope must fence out the old session's recovery policy"
        );
        assert_eq!(rows::trade_effects(&h.pool).await?, committed_rows);
        assert_eq!(rows::value(&h.pool, item).await?, settled);
        assert_eq!(rows::receipts(&h.pool, reference).await?, receipts);
        assert_eq!(antidup::totals(&h.pool).await?, committed_inventory);

        let (after_refusal, now) = store.current_session_at(lost.game_session_id).await?;
        assert!(now < deadline, "refusal must precede grace expiry");
        assert_eq!(
            after_refusal.session_state(),
            GameSessionState::Reconnectable
        );
        assert_eq!(after_refusal.current_transport(), None);
        assert_eq!(
            after_refusal.current_connection_generation(),
            published.current_connection_generation()
        );
        assert_eq!(
            after_refusal.current_control_loss_epoch(),
            published.current_control_loss_epoch()
        );
        assert_eq!(
            after_refusal.current_original_grace_deadline(),
            Some(deadline)
        );

        // A scope replacement leaves the old claim in place. The normal boot
        // reset drain can retire a crash-left claim once the original grace ends.
        drop(owner);
        let (reset_content, reset_pin) =
            reset_content(h, &restarted, pin.activation_sequence()).await?;
        let (ready, reset_epoch) =
            drain_retired_holder(h, &restarted, reset_pin.qualified_room(), deadline).await?;
        assert_eq!(
            store
                .current_session(lost.game_session_id)
                .await?
                .session_state(),
            GameSessionState::Terminal
        );
        let fresh_pin =
            super::e2e_shop_restart::channel_pin(&reset_pin, pin.activation_sequence() + 2);
        let fresh_deps = Dependencies::with_content(
            fresh_pin.clone(),
            reset_pin.qualified_room().clone(),
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let runtime = replacement_runtime(&successor, &ready.assignment, fresh_pin)?;
        let mut fresh = fresh_deps.owner_from(&h.root, &successor, &authority);
        fresh.runtime = (&runtime).into();
        fresh.evidence = &source.evidence;
        fresh.active_generation = reset_content.active();
        fresh.reset_epoch = reset_epoch;
        fresh.required_capabilities = replacement_capabilities(&ready.assignment)?;
        let fresh_backpack =
            fresh_login_backpack(&fresh, lost, ready.assignment.ownership_generation).await?;
        assert_eq!(fresh_backpack, settled.backpack);
    }
    let after = rows::value(&h.pool, item).await?;
    assert_eq!(
        after.conserved, before.conserved,
        "conservation across the complete flow"
    );
    assert_eq!(after, settled);
    assert_eq!(rows::audit_outbox(&h.pool).await?, committed_audit);
    assert_eq!(rows::receipts(&h.pool, reference).await?, receipts);
    assert_eq!(antidup::totals(&h.pool).await?, committed_inventory);
    Ok(())
}

async fn send_command(
    stream: &mut DuplexStream,
    generation: u64,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> TestResult {
    let command = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id,
            command_type,
            payload,
        },
    )
    .map_err(debug)?;
    write_frame(stream, &command).await?;
    Ok(())
}

async fn first_stream(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    npc: EntityRef,
    side: NpcTradeSide,
    recovery: Recovery,
    pool: &sqlx::PgPool,
) -> TestResult<(AdmittedSession, Vec<u8>, u64)> {
    let (mut server, client) = tokio::io::duplex(1 << 20);
    let mut client = BufReader::new(client);
    let generation = admitted.continuity.connection_generation;
    let first = admitted.continuity.next_command_id;
    let ordinal = first + 2;
    let serving = async {
        let serve = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
        let end = if recovery == Recovery::Refuse {
            serve.await
        } else {
            let (end, lost_ack) = with_lost_npc_trade_ack(serve).await;
            assert!(
                lost_ack,
                "the NPC transaction must COMMIT before losing the response"
            );
            end
        };
        drop(server);
        match end {
            ConnectionEnd::AdmittedThenDisconnected(current)
            | ConnectionEnd::AdmittedThenClosed(current, _) => Ok(current),
            unexpected => Err(format!("first shop stream ended with {unexpected:?}").into()),
        }
    };
    let driving = async {
        let mut last_sequence = await_snapshot(&mut client, generation).await?;
        let mut window = None;
        for (command_id, text) in [(first, "hi"), (first + 1, "trade")] {
            let talk = wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
                npc_actor: npc,
                text: text.into(),
            })
            .map_err(debug)?;
            send_command(
                client.get_mut(),
                generation,
                command_id,
                wire::COMMAND_TYPE_NPC_TALK_INTENT,
                &talk,
            )
            .await?;
            let mut ok = false;
            while !ok || (text == "trade" && window.is_none()) {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                last_sequence = last_sequence.max(envelope.server_sequence());
                match envelope.message_type() {
                    MessageType::CommandResult => {
                        let result = decode_command_result(envelope.payload()).map_err(debug)?;
                        assert_eq!(result.command_id, command_id);
                        assert_eq!(
                            wire::decode_npc_intent_result(result.payload).map_err(debug)?,
                            NpcIntentDisposition::Ok,
                            "NPC talk {text:?} at ordinal {command_id}"
                        );
                        ok = true;
                    }
                    MessageType::StateDelta => {
                        let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                        if delta.domain_id == wire::STATE_DOMAIN_NPC_TRADE_WINDOW {
                            let shown =
                                wire::decode_npc_trade_window(delta.payload).map_err(debug)?;
                            if shown.open.is_some() {
                                window = Some(shown);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let window = window.ok_or("no authoritative shop quote")?;
        let (quoted_npc, catalogue_revision) = window.open.ok_or("closed shop")?;
        assert_eq!(quoted_npc, npc);
        let [offer] = window.offers.as_slice() else {
            return Err("expected one shop offer".into());
        };
        assert_eq!((offer.side, offer.unit_price), (side, PRICE));
        let payload = wire::encode_npc_trade_intent(&NpcTradeIntent {
            npc_actor: npc,
            catalogue_revision,
            offer_index: 0,
            side,
            quantity: if recovery == Recovery::Refuse {
                1
            } else {
                QUANTITY
            },
            expected_unit_price: PRICE,
        })
        .map_err(debug)?;
        if recovery == Recovery::Refuse {
            capacity_purchases(&mut client, admitted, ordinal, &payload, pool).await?;
            return Ok((payload, last_sequence));
        }
        send_command(
            client.get_mut(),
            generation,
            ordinal,
            wire::COMMAND_TYPE_NPC_TRADE_INTENT,
            &payload,
        )
        .await?;
        while !client.fill_buf().await?.is_empty() {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            last_sequence = last_sequence.max(envelope.server_sequence());
            assert_ne!(
                envelope.message_type(),
                MessageType::CommandResult,
                "lost-ack ordinal received a terminal result"
            );
        }
        Ok::<_, Box<dyn std::error::Error>>((payload, last_sequence))
    };
    let (lost, (payload, last_sequence)) = tokio::time::timeout(Duration::from_secs(35), async {
        tokio::try_join!(serving, driving)
    })
    .await??;
    Ok((lost, payload, last_sequence))
}

async fn capacity_purchases(
    client: &mut BufReader<DuplexStream>,
    admitted: AdmittedSession,
    ordinal: u64,
    payload: &[u8],
    pool: &sqlx::PgPool,
) -> TestResult {
    let before = rows::value(pool, PLATE).await?;
    let reference = |command_id| {
        Ok::<_, Box<dyn std::error::Error>>(CommandRef::new(
            admitted.game_session_id,
            CommandId::new(command_id).map_err(debug)?,
        ))
    };
    let generation = admitted.continuity.connection_generation;
    assert_eq!(
        purchase_result(client, generation, ordinal, payload).await?,
        (CommandStatus::Accepted, vec![0x08, 0x01]),
        "the plate purchase with spare carry weight must commit"
    );
    let bought = rows::value(pool, PLATE).await?;
    assert_eq!(
        rows::receipts(pool, reference(ordinal)?).await?,
        [(1, 1, i64::from(PRICE), i64::from(PRICE), 0, NPC.into())]
    );
    assert_eq!(
        bought.backpack,
        (before.backpack.0 - i64::from(PRICE), before.backpack.1 + 1)
    );
    assert_eq!(bought.receipt_count, before.receipt_count + 1);
    assert_eq!(bought.conserved, before.conserved);
    let audit = rows::assert_trade_audit(pool, reference(ordinal)?).await?;
    let inventory = antidup::totals(pool).await?;

    assert_eq!(
        purchase_result(client, generation, ordinal + 1, payload).await?,
        (CommandStatus::Rejected, vec![0x08, 0x06]),
        "the same plate purchase above carry weight must be rejected"
    );
    client.get_mut().shutdown().await?;
    while !client.fill_buf().await?.is_empty() {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        assert_ne!(
            envelope.message_type(),
            MessageType::CommandResult,
            "duplicate capacity result"
        );
    }
    assert!(
        rows::receipts(pool, reference(ordinal + 1)?)
            .await?
            .is_empty(),
        "capacity refusal left a durable receipt"
    );
    assert_eq!(rows::value(pool, PLATE).await?, bought);
    assert_eq!(antidup::totals(pool).await?, inventory);
    assert_eq!(
        rows::audit_outbox(pool).await?,
        audit,
        "capacity refusal changed the audit outbox"
    );
    Ok(())
}

async fn purchase_result(
    client: &mut BufReader<DuplexStream>,
    generation: u64,
    command_id: u64,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    send_command(
        client.get_mut(),
        generation,
        command_id,
        wire::COMMAND_TYPE_NPC_TRADE_INTENT,
        payload,
    )
    .await?;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, command_id);
            return Ok((result.status, result.payload.to_vec()));
        }
    }
}

struct Replacement(AuthenticatedTransportRefV1);

impl ConnectionIdentifiers for Replacement {
    fn game_session_id(&self) -> Option<crate::foundation::GameSessionId> {
        None
    }
    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        Some(self.0)
    }
}

fn resume_frame(lost: AdmittedSession, token: &str, last_sequence: u64) -> TestResult<Vec<u8>> {
    encode_client_resume(&ClientResumeValue {
        game_session_id: lost.game_session_id,
        reconnect_material: token.as_bytes(),
        last_applied_server_sequence: last_sequence,
        schema_revision: 1,
        client_build_id: "e2e-shop",
        supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
    })
    .map_err(debug)
}

async fn reject_bad_signature(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    reference: CommandRef,
    last_sequence: u64,
) -> TestResult {
    maintain_ready(owner.root).await?;
    let token = RecoverySource::token(72)?;
    let (claims, signature) = token.rsplit_once('.').ok_or("unsigned recovery material")?;
    let first = if signature.starts_with('A') { 'B' } else { 'A' };
    let invalid = format!("{claims}.{first}{}", &signature[1..]);
    let transport = Replacement(AuthenticatedTransportRefV1::decode(&[72; 16]).map_err(debug)?);
    let (mut server, _client) = tokio::io::duplex(1 << 20);
    let result = tokio::time::timeout(
        Duration::from_secs(20),
        admit_frame(
            &mut server,
            &resume_frame(lost, &invalid, last_sequence)?,
            owner,
            &transport,
        ),
    )
    .await?;
    assert!(matches!(result, Err(ConnectionEnd::ResumeUnavailable)));
    assert!(
        owner
            .states
            .command_ingress
            .pending_reconciliation(reference),
        "bad signature consumed the pending ordinal"
    );
    Ok(())
}

fn replacement_runtime(
    successor: &NodeIncarnationProof,
    assignment: &RuntimeScopeAssignment,
    pin: ChannelContentPin,
) -> TestResult<tokio::sync::Mutex<ChannelRuntimeV1>> {
    Ok(tokio::sync::Mutex::new(
        ChannelRuntimeV1::from_committed_scope_assignment(
            assignment.scope,
            successor.fact().node_id(),
            successor.fact().registration_revision(),
            assignment.ownership_generation,
            assignment.source_revision,
            &assignment.decision_identity,
            2,
            pin,
        )
        .map_err(debug)?,
    ))
}

async fn refuse_resume_after_restart(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    last_sequence: u64,
) -> TestResult {
    maintain_ready(owner.root).await?;
    check_resume_refusal(owner, lost, last_sequence).await?;
    // Present only the stale loss marker, with no original actor or command ledger.
    // This drives the durable fencing path even if a restarted owner sees stale continuity.
    assert!(
        owner
            .states
            .lost
            .lock()
            .map_err(|_| "lost lock")?
            .insert(lost.game_session_id, lost)
            .is_none()
    );
    let refusal = check_resume_refusal(owner, lost, last_sequence).await;
    owner
        .states
        .lost
        .lock()
        .map_err(|_| "lost lock")?
        .remove(&lost.game_session_id);
    refusal
}

async fn check_resume_refusal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    last_sequence: u64,
) -> TestResult {
    let nonce = RESTART_NONCE;
    let transport = Replacement(AuthenticatedTransportRefV1::decode(&[nonce; 16]).map_err(debug)?);
    let resume = resume_frame(lost, &RecoverySource::token(nonce)?, last_sequence)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    write_frame(&mut client, &resume).await?;
    let frame = read_frame(&mut server).await?;
    let result = admit_frame(&mut server, &frame, owner, &transport).await;
    // FND-04B §22 requires fenced continuity evidence after process replacement.
    assert!(
        matches!(result, Err(ConnectionEnd::ResumeUnavailable)),
        "{result:?}"
    );
    drop(server);
    assert!(
        BufReader::new(client).fill_buf().await?.is_empty(),
        "refused resume wrote a frame"
    );
    Ok(())
}

struct FreshIdentifiers(GameSessionId, AuthenticatedTransportRefV1);

impl ConnectionIdentifiers for FreshIdentifiers {
    fn game_session_id(&self) -> Option<GameSessionId> {
        Some(self.0)
    }
    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        Some(self.1)
    }
}

async fn fresh_login_backpack(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    generation: u64,
) -> TestResult<(i64, i64)> {
    maintain_ready(owner.root).await?;
    let index = pinned_index(&*owner.runtime.lock().await, owner.active_generation)
        .ok_or("pinned item definitions")?;
    let nonce = 91;
    let ids = FreshIdentifiers(
        GameSessionId::decode(&id(nonce)).map_err(debug)?,
        AuthenticatedTransportRefV1::decode(&[nonce; 16]).map_err(debug)?,
    );
    let token = RecoverySource::fresh_token_for_generation(nonce, id(40), id(41), generation)?;
    let bootstrap = encode_client_bootstrap(&ClientBootstrapValue {
        schema_revision: 1,
        character_id: CharacterId::decode(
            lost.item_fence
                .ok_or("lost item fence")?
                .character_id
                .as_bytes(),
        )
        .map_err(debug)?,
        admission_material: token.as_bytes(),
        client_build_id: "e2e-shop",
        supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
    })
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let frame = read_frame(&mut server).await?;
        let fresh = admit_frame(&mut server, &frame, owner, &ids)
            .await
            .map_err(|error| format!("fresh login after grace: {error:?}"))?;
        assert_eq!(fresh.game_session_id, ids.0);
        assert_ne!(fresh.game_session_id, lost.game_session_id);
        assert!(
            matches!(
                fresh.first_entry,
                FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
            ),
            "fresh login first entry: {:?}",
            fresh.first_entry
        );
        let end = serve_admitted(&mut server, fresh, owner, IDLE_LIVENESS).await;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let driving = async {
        write_frame(&mut client, &bootstrap).await?;
        let frame = read_frame(&mut client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        assert_eq!(envelope.message_type(), MessageType::ServerAccepted);
        let accepted = decode_server_accepted(envelope.payload()).map_err(debug)?;
        assert_eq!(accepted.game_session_id, ids.0);
        let frame = read_frame(&mut client).await?;
        let begin = decode_wire_envelope(&frame).map_err(debug)?;
        assert_eq!(begin.message_type(), MessageType::SnapshotBegin);
        assert_eq!(
            begin.connection_generation(),
            accepted.connection_generation
        );
        let mut chunks = Vec::new();
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            assert_eq!(
                envelope.connection_generation(),
                accepted.connection_generation
            );
            match envelope.message_type() {
                MessageType::SnapshotChunk => chunks.push(envelope.payload().to_vec()),
                MessageType::SnapshotCommit => break,
                kind => return Err(format!("unexpected fresh snapshot frame: {kind:?}").into()),
            }
        }
        let backpack = snapshot_backpack(index, &chunks)?;
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(backpack)
    };
    let (_, backpack) = tokio::time::timeout(Duration::from_secs(35), async {
        tokio::try_join!(serving, driving)
    })
    .await??;
    Ok(backpack)
}

fn snapshot_backpack(index: &ItemDefinitionIndex, chunks: &[Vec<u8>]) -> TestResult<(i64, i64)> {
    let mut inventory = None;
    for chunk in chunks {
        let (_, domains) = decode_snapshot_chunk(chunk).map_err(debug)?;
        for domain in domains {
            if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                assert!(inventory.is_none(), "duplicate inventory snapshot");
                inventory = Some(decode_character_inventory(domain.payload).map_err(debug)?);
            }
        }
    }
    let inventory = inventory.ok_or("inventory snapshot")?;
    assert!(inventory.main_backpack.is_some());
    let (mut gold, mut meat) = (0, 0);
    for entry in inventory.entries {
        let (key, _) = index
            .definition_at(entry.item_definition_ref)
            .ok_or("snapshot item definition")?;
        match key {
            GOLD => gold += i64::from(entry.count.get()),
            MEAT => meat += i64::from(entry.count.get()),
            other => return Err(format!("unexpected main backpack item: {other}").into()),
        }
    }
    Ok((gold, meat))
}

async fn await_snapshot(
    stream: &mut (impl tokio::io::AsyncRead + Unpin),
    generation: u64,
) -> TestResult<u64> {
    loop {
        let frame = read_frame(stream).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::SnapshotCommit {
            assert_eq!(envelope.connection_generation(), generation);
            return Ok(envelope.server_sequence());
        }
    }
}
