use super::*;
use tokio::io::AsyncWriteExt;

use crate::foundation::{MessageType, decode_wire_envelope};

use crate::gameplay_transport::HOLDER_TICKET_REGISTERED;
use crate::gameplay_transport::connection::{
    AFTER_COMMAND_INPUT_GUARDS, ConnectionEnd, IDLE_LIVENESS, serve_admitted,
};
use tokio::sync::Notify;

use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};

use oteryn_protocol_oteryn::npc_service::{
    NpcIntentDisposition, NpcTalkIntent, NpcTradeIntent, STATE_DOMAIN_NPC_CONVERSATION,
    decode_npc_conversation, decode_npc_intent_result, encode_npc_talk_intent,
    encode_npc_trade_intent,
};

use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_state_delta,
    encode_client_command,
};

/// Capability 3 is offered only on a bundle World. Keep the native NPC test on
/// that production route, with a tiny source-qualified ground plane and no items.
pub(super) fn world(
    world: crate::foundation::WorldId,
) -> TestResult<crate::map::boot::BundleWorld> {
    world_at(world, None)
}

pub(super) fn world_at(
    world: crate::foundation::WorldId,
    placement: Option<&NpcPlacement>,
) -> TestResult<crate::map::boot::BundleWorld> {
    let (bytes, mut pins) = crate::map::boot::tests::bundle();
    let mut bundle = oteryn_world_bundle::bundle::read(&bytes)?;
    bundle.manifest.palette.truncate(1);
    bundle.manifest.palette[0].key = "oteryn:item.tibia.i100".into();
    for sector in &mut bundle.sectors {
        sector.tiles.retain(|tile| tile.x <= 3);
        for tile in &mut sector.tiles {
            tile.items.retain(|item| item.palette == 0);
        }
    }
    let start = if let Some(p) = placement {
        let dx = p.x.checked_sub(3).ok_or("placement x")?;
        for sector in &mut bundle.sectors {
            sector.floor = p.floor;
            for tile in &mut sector.tiles {
                tile.x += dx;
                tile.y += p.y;
            }
            sector.sx = sector.tiles[0].x / 32;
            sector.sy = sector.tiles[0].y / 32;
            assert!(
                sector
                    .tiles
                    .iter()
                    .all(|t| t.x / 32 == sector.sx && t.y / 32 == sector.sy)
            );
        }
        bundle.manifest.world = oteryn_world_bundle::bundle::Extent {
            min_x: (p.x / 32) * 32,
            min_y: (p.y / 32) * 32,
            max_x: (p.x / 32) * 32 + 32,
            max_y: (p.y / 32) * 32 + 32,
            floors: vec![p.floor],
        };
        crate::map::overlay::TilePos {
            x: p.x - 1,
            y: p.y,
            floor: p.floor,
        }
    } else {
        crate::map::overlay::TilePos {
            x: 2,
            y: 0,
            floor: -7,
        }
    };
    let bytes =
        oteryn_world_bundle::writer::write(&bundle.manifest, &bundle.sectors, &Default::default())?;
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start,
        },
        world,
        crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
        |_| None,
    )
    .map_err(debug)
}

/// Keep one conversation for a complete choice/confirmation sequence. A new connection
/// greets again; session command receipts still deduplicate repeated command ids.
pub(in crate::gameplay_transport::monk_save::postgres_tests) async fn talk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    commands: &[(u64, &str)],
) -> TestResult {
    conversation(
        owner,
        admitted,
        npc,
        commands,
        Some(NpcIntentDisposition::Ok),
        None,
        &[],
    )
    .await
}

pub(in crate::gameplay_transport::monk_save::postgres_tests) async fn talk_with_final_reply(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    commands: &[(u64, &str)],
    reply: &str,
) -> TestResult {
    talk_with_replies(owner, admitted, npc, commands, &[reply]).await
}

/// `replies` belong to the last commands, in their order.
pub(in crate::gameplay_transport::monk_save::postgres_tests) async fn talk_with_replies(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    commands: &[(u64, &str)],
    replies: &[&str],
) -> TestResult {
    conversation(
        owner,
        admitted,
        npc,
        commands,
        Some(NpcIntentDisposition::Ok),
        None,
        replies,
    )
    .await
}

pub(in crate::gameplay_transport::monk_save::postgres_tests) async fn talk_refused(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    commands: &[(u64, &str)],
) -> TestResult {
    conversation(
        owner,
        admitted,
        npc,
        commands,
        Some(NpcIntentDisposition::Rejected),
        None,
        &[],
    )
    .await
}

/// Park foreign work only after this connection has passed its retained-NPC recovery
/// and the task choice has been acknowledged. The confirmation then reaches the
/// generic pre-mutation lane gate without bypassing the production recovery owner.
pub(super) async fn talk_refused_with_parked_confirmation(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    commands: &[(u64, &str)],
) -> TestResult {
    let (command_id, text) = commands.last().ok_or("confirmation command")?;
    assert_eq!(*text, "yes");
    conversation(
        owner,
        admitted,
        npc,
        commands,
        Some(NpcIntentDisposition::Rejected),
        Some(ConfirmationBlock::ParkLane(*command_id)),
        &[],
    )
    .await
}

#[derive(Clone, Copy)]
enum ConfirmationBlock {
    ParkLane(u64),
    Hold { command_id: u64, exhaust: bool },
}

pub(super) async fn talk_with_busy_holder(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    exhaust: bool,
) -> TestResult {
    let commands = if exhaust {
        [(1, "hi"), (2, "yes"), (3, "yes")]
    } else {
        [(1, "hi"), (2, "yes"), (3, "hi")]
    };
    conversation(
        owner,
        admitted,
        npc,
        &commands,
        Some(NpcIntentDisposition::Ok),
        Some(ConfirmationBlock::Hold {
            command_id: 2,
            exhaust,
        }),
        &[],
    )
    .await
}

pub(super) async fn talk_interrupted(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    commands: &[(u64, &str)],
) -> TestResult {
    conversation(owner, admitted, npc, commands, None, None, &[]).await
}

async fn conversation(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    commands: &[(u64, &str)],
    expected_last: Option<NpcIntentDisposition>,
    block: Option<ConfirmationBlock>,
    expected_replies: &[&str],
) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let before = *admitted;
    let parked_lane = match block {
        Some(ConfirmationBlock::ParkLane(id)) => Some((id, owner.spell_lane.clone())),
        _ => None,
    };
    let holder_test = matches!(block, Some(ConfirmationBlock::Hold { .. }));
    let gate = Arc::new((Notify::new(), Notify::new()));
    let queued = Arc::new(Notify::new());
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let serve = serve_admitted(&mut server, before, owner, IDLE_LIVENESS);
        let ended = if holder_test {
            AFTER_COMMAND_INPUT_GUARDS
                .scope(
                    Arc::clone(&gate),
                    HOLDER_TICKET_REGISTERED.scope(Arc::clone(&queued), serve),
                )
                .await
        } else {
            serve.await
        };
        drop(server);
        ended
    };
    let driving = async {
        let mut expected_next = before.continuity.next_command_id;
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let mut sent = 0_usize;
        for (offset, (command_id, text)) in commands.iter().enumerate() {
            let last = offset + 1 == commands.len();
            let expected_reply = (offset + expected_replies.len())
                .checked_sub(commands.len())
                .and_then(|reply| expected_replies.get(reply));
            let replay = *command_id < expected_next;
            if !replay {
                expected_next = command_id.checked_add(1).ok_or("command exhaustion")?;
                // The server takes four utterances a second (a retained replay does not
                // count), so a longer conversation waits out the window like a player.
                sent += 1;
                if sent > 1 && sent % 4 == 1 {
                    tokio::time::sleep(std::time::Duration::from_millis(1_100)).await;
                }
            }
            if let Some((target, lane)) = parked_lane.as_ref()
                && command_id == target
            {
                assert!(last && !replay, "park only before the fresh confirmation");
                let mut permit = lane.acquire().await.map_err(|_| "unexpected parked lane")?;
                permit.open_commit_window((), |_| Box::new(())).park();
                drop(permit);
            }
            let payload = encode_npc_talk_intent(&NpcTalkIntent {
                npc_actor: npc,
                text: (*text).into(),
            })
            .map_err(debug)?;
            let frame = encode_client_command(
                before.continuity.connection_generation,
                &ClientCommandValue {
                    command_id: *command_id,
                    command_type: 7,
                    payload: &payload,
                },
            )
            .map_err(debug)?;
            write_frame(&mut client, &frame).await?;
            let mut holder = None;
            let mut exhaust = false;
            if holder_test {
                gate.0.notified().await;
                if let Some(ConfirmationBlock::Hold {
                    command_id: target,
                    exhaust: held_until_reply,
                }) = block
                    && *command_id == target
                {
                    owner.root.await_ready().await?;
                    holder = Some(owner.root.issue_ready_semantic_pass().await?);
                    exhaust = held_until_reply;
                }
                gate.1.notify_one();
                if holder.is_some() {
                    queued.notified().await;
                    if !exhaust && let Some(held) = holder.take() {
                        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                    }
                }
            }
            let mut result_received = false;
            let mut lines = None;
            let mut answered = false;
            loop {
                let frame = match read_frame(&mut client).await {
                    Err(error)
                        if last
                            && expected_last.is_none()
                            && error.kind() == std::io::ErrorKind::UnexpectedEof =>
                    {
                        return Ok(());
                    }
                    result => result?,
                };
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(result.command_id, *command_id);
                    let expected = if exhaust {
                        NpcIntentDisposition::RateLimited
                    } else if last {
                        expected_last.ok_or("unknown command was sequenced")?
                    } else {
                        NpcIntentDisposition::Ok
                    };
                    let status = if replay {
                        CommandStatus::DuplicateReplay
                    } else if expected == NpcIntentDisposition::Rejected {
                        CommandStatus::Rejected
                    } else {
                        CommandStatus::Accepted
                    };
                    assert_eq!(
                        result.status, status,
                        "{command_id}: {text}; NPC payload {:?}",
                        result.payload
                    );
                    assert_eq!(
                        decode_npc_intent_result(result.payload).map_err(debug)?,
                        expected,
                        "{command_id}: {text}"
                    );
                    if let Some(held) = holder.take() {
                        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                    }
                    result_received = true;
                } else if !expected_replies.is_empty()
                    && envelope.message_type() == MessageType::StateDelta
                {
                    let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                    if delta.domain_id == STATE_DOMAIN_NPC_CONVERSATION {
                        let reply = decode_npc_conversation(delta.payload).map_err(debug)?;
                        // An NPC without a greeting line opens the talk with an empty reply.
                        answered = true;
                        if !reply.lines.is_empty() {
                            lines = Some(reply.lines);
                        }
                    }
                }
                if result_received
                    && (expected_replies.is_empty()
                        || lines.is_some()
                        || (expected_reply.is_none() && answered))
                {
                    break;
                }
            }
            if let Some(&expected) = expected_reply {
                assert_eq!(lines.ok_or("Grizzly reply")?, [expected], "{text}");
            }
        }
        client.shutdown().await?;
        Ok(())
    };
    let (ended, result): (_, TestResult) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        super::super::fixture::join_two(serving, driving),
    )
    .await?;
    if let ConnectionEnd::AdmittedThenDisconnected(current)
    | ConnectionEnd::AdmittedThenClosed(current, _) = &ended
    {
        *admitted = *current;
    }
    result.map_err(|error| format!("Grizzly conversation ended {ended:?}: {error}").into())
}

/// Real command 8 after command 7 opens the standard window. A fixture-only point change
/// between those commands proves that the display cache is never mutation authority.
pub(in crate::gameplay_transport::monk_save::postgres_tests) async fn trade(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    first_id: u64,
    intent: &NpcTradeIntent,
    points_after_window: Option<i64>,
    replay: bool,
) -> TestResult<Vec<NpcIntentDisposition>> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let before = *admitted;
    let mut commands = vec![
        (
            first_id,
            7,
            encode_npc_talk_intent(&NpcTalkIntent {
                npc_actor: intent.npc_actor,
                text: "hi".into(),
            })
            .map_err(debug)?,
        ),
        (
            first_id + 1,
            7,
            encode_npc_talk_intent(&NpcTalkIntent {
                npc_actor: intent.npc_actor,
                text: "trade".into(),
            })
            .map_err(debug)?,
        ),
        (
            first_id + 2,
            8,
            encode_npc_trade_intent(intent).map_err(debug)?,
        ),
    ];
    if replay {
        commands.push((
            first_id + 2,
            8,
            encode_npc_trade_intent(intent).map_err(debug)?,
        ));
    }
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let ended = serve_admitted(&mut server, before, owner, IDLE_LIVENESS).await;
        drop(server);
        ended
    };
    let driving = async {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let mut results = Vec::new();
        for (command_id, command_type, payload) in commands {
            write_frame(
                &mut client,
                &encode_client_command(
                    before.continuity.connection_generation,
                    &ClientCommandValue {
                        command_id,
                        command_type,
                        payload: &payload,
                    },
                )
                .map_err(debug)?,
            )
            .await?;
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() != MessageType::CommandResult {
                    continue;
                }
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(result.command_id, command_id);
                let disposition = decode_npc_intent_result(result.payload).map_err(debug)?;
                if command_type == 8 {
                    results.push(disposition);
                } else {
                    assert_eq!(result.status, CommandStatus::Accepted);
                    assert_eq!(disposition, NpcIntentDisposition::Ok);
                }
                break;
            }
            if command_id == first_id + 1
                && let Some(points) = points_after_window
            {
                seed(h, &[(quest::POINTS_STORAGE, points)]).await?;
            }
        }
        client.shutdown().await?;
        Ok(results)
    };
    let (ended, result): (_, TestResult<Vec<NpcIntentDisposition>>) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        super::super::fixture::join_two(serving, driving),
    )
    .await?;
    if let ConnectionEnd::AdmittedThenDisconnected(current)
    | ConnectionEnd::AdmittedThenClosed(current, _) = &ended
    {
        *admitted = *current;
    }
    result.map_err(|error| format!("Grizzly shop ended {ended:?}: {error}").into())
}
