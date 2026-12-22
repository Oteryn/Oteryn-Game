use super::classic_quests_fixtures::install_positions;
use super::fixture::{Harness, debug, id, run};
use super::item_look_fixtures::seed_main_backpack;
use super::l6_paradox_native_fixtures::set_clock;
use super::quest_world_callbacks_fixtures::boxed_quest_connection;
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{AdmittedSession, ConnectionEnd, FirstEntryOutcome};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::npc_service::{self as wire, NpcIntentDisposition, NpcTalkIntent};
use oteryn_protocol_oteryn::world_spatial_entities::{
    CAPABILITY_WORLD_SPATIAL_ENTITIES, EntityRef,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_state_delta,
    decode_wire_envelope, encode_client_command,
};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

const PAULIE: &str = "oteryn:npc.paulie";
const GOLD: &str = "oteryn:item.tibia.i3031";
const PLATINUM: &str = "oteryn:item.tibia.i3035";
const CRYSTAL: &str = "oteryn:item.tibia.i3043";

#[test]
fn framed_coin_exchange_confirms_and_conserves_carried_value() -> TestResult {
    run_case(
        "framed_coin_exchange_confirms_and_conserves_carried_value",
        Case::Happy,
    )
}

#[test]
fn coin_exchange_refuses_confirmation_after_walking_out_of_range() -> TestResult {
    run_case(
        "coin_exchange_refuses_confirmation_after_walking_out_of_range",
        Case::Range,
    )
}

#[test]
fn coin_exchange_discards_the_quote_when_the_client_greets_another_npc() -> TestResult {
    run_case(
        "coin_exchange_discards_the_quote_when_the_client_greets_another_npc",
        Case::Switch,
    )
}

#[test]
fn coin_exchange_resume_before_confirmation_fences_the_superseded_generation() -> TestResult {
    run_case(
        "coin_exchange_resume_before_confirmation_fences_the_superseded_generation",
        Case::Stale,
    )
}

#[test]
fn coin_exchange_replays_one_historical_reply_after_the_socket_loses_confirmation() -> TestResult {
    run_case(
        "coin_exchange_replays_one_historical_reply_after_the_socket_loses_confirmation",
        Case::LostReply,
    )
}

#[test]
fn coin_exchange_matches_crystal_prompt_order_and_denomination_boundaries() -> TestResult {
    run_case(
        "coin_exchange_matches_crystal_prompt_order_and_denomination_boundaries",
        Case::Parity,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Happy,
    Range,
    Switch,
    Stale,
    LostReply,
    Parity,
}

fn run_case(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                reset();
                let h =
                    Harness::create_with_admission_seed(admin, "f_e02_wire", true, false).await?;
                let result = exercise(&h, case).await;
                h.cleanup().await?;
                result
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "E02 scenario thread panicked")??;
    println!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn exercise(h: &Harness, case: Case) -> TestResult {
    use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
    let recovery = if matches!(case, Case::Stale | Case::LostReply) {
        let source = RecoverySource::start(h).await?;
        prepare_owned_session(h).await?;
        Some(source)
    } else {
        prepare_current_session(h).await?;
        None
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = activated_with_loot_tables(world, None);
    let active = controller.active().ok_or("active content")?;
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        pin.qualified_room().map_revision_digest(),
        (2, 0, 7),
    );
    let deps = Dependencies::with_content_and_capacity(
        channel_pin,
        crate::content::qualify_native_entry_room(world).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        3,
    )?;
    let (consumer, clock, _, _) = purchase_fixture::current(id(40));
    let coordinator =
        SpellPremiumCoordinator::new(consumer, Some(clock), None, Some(h.root.clone()));
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    if let Some(source) = &recovery {
        owner.evidence = &source.evidence;
    }
    owner.premium_coordinator = Some(&coordinator);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let session = admitted.game_session_id;
    owner.admit_premium(id(40), session);
    super::tutorial_vitals_fixture::publish_native_activation(h, &pin).await?;
    let start = {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position()
    };
    let spot = Position {
        x: u16::try_from(start.x + 1)?,
        y: u16::try_from(start.y)?,
        floor: -i8::try_from(start.floor)?,
    };
    let (npc, alternate) = if case == Case::Switch {
        let [npc, alternate] = install_positions(
            &owner,
            &admitted,
            [PAULIE, "oteryn:npc.lokur"],
            [
                spot,
                Position {
                    x: spot.x - 1,
                    y: spot.y + 1,
                    ..spot
                },
            ],
        )
        .await?;
        (npc, Some(alternate))
    } else {
        let [npc] = install_positions(&owner, &admitted, [PAULIE], [spot]).await?;
        (npc, None)
    };
    let fence = super::death_ml_loss_composed_fixtures::current_fence(&owner, session).await?;
    admitted.item_fence = Some(fence.item_fence());
    deps.initialize(&owner).await;
    use crate::gameplay_transport::capabilities::{
        BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
    };
    // The pre-admitted entry-room fixture stands in for a World transport
    // with the same capabilities as the existing framed NPC-shop cases.
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[
            wire::CAPABILITY_NPC_SERVICE_V1,
            oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
        ],
    )
    .ok_or("World NPC service capabilities")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .command_selected(wire::COMMAND_TYPE_NPC_TALK_INTENT)
    );
    let seed: &[(&str, i64)] = match case {
        Case::Parity => &[(GOLD, 100), (PLATINUM, 100), (CRYSTAL, 1)],
        Case::Happy => &[(GOLD, 100), (GOLD, 100), (GOLD, 99)],
        _ => &[(GOLD, 100), (GOLD, 100), (GOLD, 1)],
    };
    seed_main_backpack(h, seed).await?;
    exchange_on_connection(h, &owner, admitted, npc, alternate, case).await
}

async fn happy_exchange(
    client: &mut DuplexStream,
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    npc: EntityRef,
) -> TestResult {
    // Crystal 201189f8 data-global/npc/paulie.lua:231-255 defines the
    // prompt order, 100:1 rate and the reply for an insufficient remainder.
    // data/libs/functions/functions.lua:115-122 extracts the first digit run.
    let before = coins(h).await?;
    assert_eq!(before, [299, 0, 0]);
    let mut expected = before;
    for (offset, (text, line)) in [
        ("hi", None),
        (
            "Please CHANGE GOLD!",
            Some("How many platinum coins would you like to get?"),
        ),
        (
            "make it 2 platinum",
            Some("So you would like me to change 200 of your gold coins into 2 platinum coins?"),
        ),
        ("yes please", Some("Here you are.")),
        (
            "change gold",
            Some("How many platinum coins would you like to get?"),
        ),
        (
            "1",
            Some("So you would like me to change 100 of your gold coins into 1 platinum coins?"),
        ),
        ("yes", Some("Sorry, you do not have enough gold coins.")),
    ]
    .into_iter()
    .enumerate()
    {
        set_clock(owner, owner.owner_now().get() + 1_000_000)?;
        let reply = talk(
            client,
            admitted,
            admitted.continuity.next_command_id + u64::try_from(offset)?,
            npc,
            text,
        )
        .await?;
        assert_eq!(
            reply.open,
            Some((npc, wire::NpcConversationState::Open)),
            "{text}"
        );
        if let Some(line) = line {
            assert_eq!(reply.lines, [line], "{text}");
        } else {
            assert_eq!(reply.lines.len(), 1, "Paulie greeting");
        }
        if offset == 3 {
            expected = [99, 2, 0];
        }
        assert_eq!(coins(h).await?, expected, "carried coins after {text}");
    }
    let gold_value = |[gold, platinum, crystal]: [i64; 3]| gold + 100 * platinum + 10_000 * crystal;
    assert_eq!(gold_value(before), gold_value(coins(h).await?));
    assert_eq!(receipt_count(h).await?, 2);
    Ok(())
}

async fn talk(
    stream: &mut DuplexStream,
    admitted: AdmittedSession,
    command_id: u64,
    npc: EntityRef,
    text: &str,
) -> TestResult<wire::NpcConversation> {
    send_talk(
        stream,
        admitted.continuity.connection_generation,
        command_id,
        npc,
        text,
    )
    .await?;
    read_talk(stream, admitted, command_id, text)
        .await
        .map(|(reply, _)| reply)
}

async fn send_talk(
    stream: &mut DuplexStream,
    generation: u64,
    command_id: u64,
    npc: EntityRef,
    text: &str,
) -> TestResult {
    let payload = wire::encode_npc_talk_intent(&NpcTalkIntent {
        npc_actor: npc,
        text: text.into(),
    })
    .map_err(debug)?;
    let frame = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id,
            command_type: wire::COMMAND_TYPE_NPC_TALK_INTENT,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    write_frame(stream, &frame).await?;
    Ok(())
}

async fn read_talk(
    stream: &mut DuplexStream,
    admitted: AdmittedSession,
    command_id: u64,
    text: &str,
) -> TestResult<(wire::NpcConversation, u64)> {
    let mut acknowledged = false;
    let mut conversation = None;
    loop {
        let frame = read_frame(stream).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::CommandResult => {
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(result.command_id, command_id);
                assert_eq!(result.status, CommandStatus::Accepted, "{text}");
                assert_eq!(
                    wire::decode_npc_intent_result(result.payload).map_err(debug)?,
                    NpcIntentDisposition::Ok,
                    "{text}"
                );
                acknowledged = true;
            }
            MessageType::StateDelta => {
                let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                if acknowledged && delta.domain_id == wire::STATE_DOMAIN_NPC_CONVERSATION {
                    conversation = Some((
                        wire::decode_npc_conversation(delta.payload).map_err(debug)?,
                        envelope.server_sequence(),
                    ));
                }
            }
            MessageType::LivenessProbe => {
                super::qengine_rewards_fixtures::acknowledge_probe(
                    stream,
                    admitted.continuity.connection_generation,
                    envelope.payload(),
                )
                .await?;
            }
            _ => {}
        }
        if acknowledged && let Some(reply) = conversation {
            return Ok(reply);
        }
    }
}

async fn coins(h: &Harness) -> TestResult<[i64; 3]> {
    let mut totals = [0; 3];
    for (total, key) in totals.iter_mut().zip([GOLD, PLATINUM, CRYSTAL]) {
        *total = sqlx::query_scalar(
            "SELECT coalesce(sum(i.quantity), 0)::bigint
               FROM game_item_instances i
               JOIN game_item_container_entries e USING (item_instance_id)
              WHERE e.character_id = encode($1,'hex')::uuid
                AND i.definition_production_key = $2 AND i.lifecycle = 1",
        )
        .bind(id(41).as_slice())
        .bind(key)
        .fetch_one(&h.pool)
        .await?;
    }
    Ok(totals)
}

async fn check_resume(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    npc: EntityRef,
    last_applied_server_sequence: u64,
    confirmation_sent: bool,
) -> TestResult {
    use super::house_transfer_fixtures::{RecoveryIdentifiers, RecoverySource};
    use crate::gameplay_transport::connection::{
        ControlLossResult, FreshAdmissionAuthority, admit_frame,
    };
    use oteryn_protocol_oteryn::recovery::{ClientResumeValue, encode_client_resume};

    super::maintain_ready(owner.root).await?;
    assert_eq!(
        owner.lose_control(lost, Duration::ZERO, None).await,
        ControlLossResult::Recorded,
    );
    let token = RecoverySource::token(81)?;
    let resume = encode_client_resume(&ClientResumeValue {
        game_session_id: lost.game_session_id,
        reconnect_material: token.as_bytes(),
        last_applied_server_sequence,
        schema_revision: 1,
        client_build_id: "e02-wire",
        supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
    })
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let ordinal = lost.continuity.next_command_id;
    let generation = lost.continuity.connection_generation + 1;
    let serving = async {
        let request = read_frame(&mut server).await?;
        let admitted = admit_frame(&mut server, &request, owner, &RecoveryIdentifiers(81))
            .await
            .map_err(debug)?;
        assert_eq!(admitted.game_session_id, lost.game_session_id);
        assert_eq!(admitted.continuity.connection_generation, generation);
        assert_eq!(admitted.continuity.next_command_id, ordinal);
        let end = boxed_quest_connection(&mut server, admitted, owner).await;
        drop(server);
        Ok::<_, Box<dyn std::error::Error>>(end)
    };
    let driving = async {
        write_frame(&mut client, &resume).await?;
        let frame = read_frame(&mut client).await?;
        assert_eq!(
            decode_wire_envelope(&frame).map_err(debug)?.message_type(),
            MessageType::ServerResumeAccepted,
        );
        await_snapshot(&mut client).await?;
        if !confirmation_sent {
            // The replacement transport must not inherit an unconfirmed quote.
            set_clock(owner, owner.owner_now().get() + 1_000_000)?;
            send_talk(&mut client, generation, ordinal, npc, "yes").await?;
            assert_talk_disposition(&mut client, ordinal, NpcIntentDisposition::NoConversation)
                .await?;
            // The old generation cannot apply even the replacement's next unused ordinal.
            send_talk(
                &mut client,
                lost.continuity.connection_generation,
                ordinal + 1,
                npc,
                "yes",
            )
            .await?;
            let mut refused = false;
            loop {
                match read_frame(&mut client).await {
                    Ok(frame) => {
                        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                        assert_ne!(envelope.message_type(), MessageType::CommandResult);
                        if envelope.message_type() == MessageType::ProtocolError {
                            let error =
                                oteryn_protocol_oteryn::decode_protocol_error(envelope.payload())
                                    .map_err(debug)?;
                            assert_eq!(error.error_code, oteryn_protocol_oteryn::FoundationProtocolError::StaleConnectionGeneration.code());
                            assert!(!refused, "one generation refusal");
                            refused = true;
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                    Err(error) => return Err(error.into()),
                }
            }
            assert!(
                refused,
                "the old generation must receive its protocol refusal"
            );
        } else {
            // Replay the same intent and original ordinal. Recovered dialogue is
            // emitted after the replacement snapshot and before this duplicate result.
            send_talk(&mut client, generation, ordinal - 1, npc, "yes").await?;
            let mut replies = Vec::new();
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                match envelope.message_type() {
                    MessageType::CommandResult => {
                        let result = decode_command_result(envelope.payload()).map_err(debug)?;
                        assert_eq!(result.command_id, ordinal - 1);
                        assert_eq!(result.status, CommandStatus::DuplicateReplay);
                        assert_eq!(
                            wire::decode_npc_intent_result(result.payload).map_err(debug)?,
                            NpcIntentDisposition::Ok
                        );
                        break;
                    }
                    MessageType::StateDelta => {
                        let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                        if delta.domain_id == wire::STATE_DOMAIN_NPC_CONVERSATION {
                            let reply =
                                wire::decode_npc_conversation(delta.payload).map_err(debug)?;
                            assert_eq!(reply.open, None);
                            replies.extend(reply.lines);
                        }
                    }
                    _ => {}
                }
            }
            assert_eq!(replies, ["Here you are."], "one historical exchange reply");
            client.shutdown().await?;
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let (end, ()) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(serving, driving)
    })
    .await??;
    assert!(
        matches!(
            end,
            ConnectionEnd::AdmittedThenDisconnected(_) | ConnectionEnd::AdmittedThenClosed(_, _)
        ),
        "{end:?}"
    );
    let expected = if confirmation_sent {
        (1, [1, 2, 0])
    } else {
        (0, [201, 0, 0])
    };
    assert_eq!((receipt_count(h).await?, coins(h).await?), expected);
    Ok(())
}

async fn receipt_count(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_coin_exchange_receipts")
            .fetch_one(&h.pool)
            .await?,
    )
}

async fn check_crystal_parity(
    client: &mut DuplexStream,
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    npc: EntityRef,
) -> TestResult {
    // Crystal 201189f8 data-global/npc/paulie.lua:231-337 gives both exchange
    // directions, branch precedence, and the 100:1 thresholds.
    let mut command = admitted.continuity.next_command_id;
    let mut carried = [100, 100, 1];
    for (words, line, settled) in [
        ("hi", None, None),
        (
            "change platinum",
            Some("Would you like to change your platinum coins into gold or crystal?"),
            None,
        ),
        (
            "crystal or gold",
            Some("How many platinum coins would you like to change into gold?"),
            None,
        ),
        (
            "change 1 platinum",
            Some(
                "So you would like me to change 1 of your platinum coins into 100 gold coins for you?",
            ),
            None,
        ),
        ("yes please", Some("Here you are."), Some([200, 99, 1])),
        (
            "change platinum",
            Some("Would you like to change your platinum coins into gold or crystal?"),
            None,
        ),
        (
            "crystal please",
            Some("How many crystal coins would you like to get?"),
            None,
        ),
        (
            "1 crystal",
            Some(
                "So you would like me to change 100 of your platinum coins into 1 crystal coins for you?",
            ),
            None,
        ),
        (
            "yes",
            Some("Sorry, you do not have enough platinum coins."),
            None,
        ),
        (
            "change gold",
            Some("How many platinum coins would you like to get?"),
            None,
        ),
        (
            "1 platinum",
            Some("So you would like me to change 100 of your gold coins into 1 platinum coins?"),
            None,
        ),
        ("yes", Some("Here you are."), Some([100, 100, 1])),
        (
            "change platinum",
            Some("Would you like to change your platinum coins into gold or crystal?"),
            None,
        ),
        (
            "crystal",
            Some("How many crystal coins would you like to get?"),
            None,
        ),
        (
            "1",
            Some(
                "So you would like me to change 100 of your platinum coins into 1 crystal coins for you?",
            ),
            None,
        ),
        ("yes", Some("Here you are."), Some([100, 0, 2])),
        (
            "change crystal",
            Some("How many crystal coins would you like to change into platinum?"),
            None,
        ),
        (
            "1",
            Some(
                "So you would like me to change 1 of your crystal coins into 100 platinum coins for you?",
            ),
            None,
        ),
        ("yes", Some("Here you are."), Some([100, 100, 1])),
    ] {
        set_clock(owner, owner.owner_now().get() + 1_000_000)?;
        let reply = talk(client, admitted, command, npc, words).await?;
        command += 1;
        assert_eq!(
            reply.open,
            Some((npc, wire::NpcConversationState::Open)),
            "{words}"
        );
        if let Some(line) = line {
            assert_eq!(reply.lines, [line], "{words} at command {command}");
        }
        if let Some(after) = settled {
            carried = after;
        }
        assert_eq!(coins(h).await?, carried, "{words} at command {command}");
    }
    Ok(())
}

async fn exchange_on_connection(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    npc: EntityRef,
    alternate: Option<EntityRef>,
    case: Case,
) -> TestResult {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = boxed_quest_connection(&mut server, admitted, owner).await;
        drop(server);
        match end {
            ConnectionEnd::AdmittedThenDisconnected(lost)
            | ConnectionEnd::AdmittedThenClosed(lost, _) => Ok(lost),
            _ => Err(format!("coin exchange connection ended with {end:?}").into()),
        }
    };
    let driving = async {
        await_snapshot(&mut client).await?;
        match case {
            Case::Happy => happy_exchange(&mut client, h, owner, admitted, npc).await?,
            Case::Parity => check_crystal_parity(&mut client, h, owner, admitted, npc).await?,
            _ => {}
        }
        if matches!(case, Case::Happy | Case::Parity) {
            client.shutdown().await?;
            return Ok(0);
        }
        let generation = admitted.continuity.connection_generation;
        let mut command = admitted.continuity.next_command_id;
        let mut last_applied = 0;
        for text in ["hi", "change gold", "2"] {
            set_clock(owner, owner.owner_now().get() + 1_000_000)?;
            send_talk(&mut client, generation, command, npc, text).await?;
            let (reply, sequence) = read_talk(&mut client, admitted, command, text).await?;
            assert_eq!(reply.open, Some((npc, wire::NpcConversationState::Open)));
            if text == "2" {
                assert_eq!(
                    reply.lines,
                    [
                        "So you would like me to change 200 of your gold coins into 2 platinum coins?"
                    ]
                );
            }
            last_applied = sequence;
            command += 1;
        }
        assert_eq!((receipt_count(h).await?, coins(h).await?), (0, [201, 0, 0]));
        match case {
            Case::Range => {
                {
                    let mut runtime = owner.runtime.lock().await;
                    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
                    let mut movement = runtime.borrow_movement_position();
                    let mut position = movement.read(actor).map_err(debug)?;
                    for _ in 0..=wire::TALK_RANGE_TILES {
                        let mut next = position.position();
                        next.y += 1;
                        position = movement.commit_grid_step(position, next).map_err(debug)?;
                    }
                }
                set_clock(owner, owner.owner_now().get() + 1_000_000)?;
                send_talk(&mut client, generation, command, npc, "yes").await?;
                assert_talk_disposition(&mut client, command, NpcIntentDisposition::NotInRange)
                    .await?;
            }
            Case::Switch => {
                let other = alternate.ok_or("second banker")?;
                set_clock(owner, owner.owner_now().get() + 1_000_000)?;
                let reply = talk(&mut client, admitted, command, other, "hi").await?;
                assert_eq!(reply.open, Some((other, wire::NpcConversationState::Open)));
                set_clock(owner, owner.owner_now().get() + 1_000_000)?;
                send_talk(&mut client, generation, command + 1, npc, "yes").await?;
                // The NPC ingress accepts the speech. Paulie's discarded quote gives it
                // no settlement to apply.
                assert_talk_disposition(&mut client, command + 1, NpcIntentDisposition::Ok).await?;
            }
            Case::LostReply => {
                set_clock(owner, owner.owner_now().get() + 1_000_000)?;
                send_talk(&mut client, generation, command, npc, "yes").await?;
                while coins(h).await? == [201, 0, 0] {
                    tokio::task::yield_now().await;
                }
                assert_eq!((receipt_count(h).await?, coins(h).await?), (1, [1, 2, 0]));
                // Drop the old transport with its reply still unread.
                drop(client);
                return Ok(last_applied);
            }
            Case::Stale => {}
            Case::Happy | Case::Parity => return Err("unexpected follow-up case".into()),
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(last_applied)
    };
    let (lost, last_applied) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(serving, driving)
    })
    .await??;
    if matches!(case, Case::Stale | Case::LostReply) {
        check_resume(h, owner, lost, npc, last_applied, case == Case::LostReply).await?;
    } else if matches!(case, Case::Range | Case::Switch) {
        assert_eq!((receipt_count(h).await?, coins(h).await?), (0, [201, 0, 0]));
    }
    Ok(())
}

async fn await_snapshot(stream: &mut DuplexStream) -> TestResult {
    loop {
        let frame = read_frame(stream).await?;
        if decode_wire_envelope(&frame).map_err(debug)?.message_type()
            == MessageType::SnapshotCommit
        {
            return Ok(());
        }
    }
}

async fn assert_talk_disposition(
    stream: &mut DuplexStream,
    command_id: u64,
    disposition: NpcIntentDisposition,
) -> TestResult {
    loop {
        let frame = read_frame(stream).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, command_id);
            assert_eq!(result.status, CommandStatus::Accepted);
            assert_eq!(
                wire::decode_npc_intent_result(result.payload).map_err(debug)?,
                disposition
            );
            return Ok(());
        }
    }
}
