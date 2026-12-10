//! Shared promotion socket driver for P20 PostgreSQL cases.
use super::TestResult;
use super::fixture::{Harness, debug, id};
use super::srx3_native_source_cast_fixtures::NativeOwnerClock;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, IDLE_LIVENESS, serve_admitted,
};
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use tokio::io::AsyncWriteExt;

pub(super) async fn purse(h: &Harness) -> TestResult<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_promotions),
                (SELECT count(*) FROM game_character_npc_purchase_receipts),
                (SELECT count(*) FROM game_item_fee_burns),
                (SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid)"
    ).bind(id(71).as_slice()).fetch_one(&h.pool).await?)
}

pub(super) enum Confirmation {
    Current,
    ReplayConfirmed,
    Expired,
    DropReply,
}

pub(super) fn record(label: &str, payload: &[u8]) {
    if std::env::var_os("OTERYN_P20_RECORD").is_some() {
        println!("P20_RECORD {label} {payload:?}");
    }
}

pub(super) async fn assert_promotion_dialogue(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    npc: EntityRef,
    greeting: &str,
    confirmation: Confirmation,
    expected: &str,
) -> TestResult<(AdmittedSession, Vec<u8>)> {
    use crate::gameplay_transport::tcp_tls::FAIL_FRAME_WRITE;
    use oteryn_protocol_oteryn::npc_service::{
        COMMAND_TYPE_NPC_TALK_INTENT, STATE_DOMAIN_NPC_CONVERSATION, decode_npc_conversation,
        decode_npc_intent_result, encode_npc_talk_intent,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, decode_command_result,
        decode_snapshot_chunk, decode_state_delta, decode_wire_envelope, encode_client_command,
    };
    use oteryn_session::{read_frame, write_frame};

    let clock = NativeOwnerClock::new(owner);
    let base = owner.owner_now().get();
    let (mut server, mut peer) = tokio::io::duplex(1 << 20);
    let drop_reply = matches!(confirmation, Confirmation::DropReply);
    let serving = async move {
        let serve = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
        let end = if drop_reply {
            FAIL_FRAME_WRITE
                .scope(
                    |frame| {
                        decode_wire_envelope(frame).is_ok_and(|envelope| {
                            envelope.message_type() == MessageType::CommandResult
                                && decode_command_result(envelope.payload()).is_ok_and(|reply| {
                                    reply.command_id == 3
                                        && reply.status == CommandStatus::Accepted
                                        && decode_npc_intent_result(reply.payload).ok()
                                            == Some(NpcIntentDisposition::Ok)
                                })
                        })
                    },
                    serve,
                )
                .await
        } else {
            serve.await
        };
        drop(server);
        match end {
            ConnectionEnd::AdmittedThenDisconnected(session) => Ok(session),
            otherwise => Err(format!("promotion connection ended as {otherwise:?}")),
        }
    };
    let driving = async {
        loop {
            let frame = read_frame(&mut peer).await?;
            let envelope = decode_wire_envelope(&frame)?;
            match envelope.message_type() {
                MessageType::SnapshotCommit => break,
                MessageType::SnapshotChunk => {
                    for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                        if domain.domain_id == 1 {
                            record("current-spawn", domain.payload);
                        }
                    }
                }
                _ => {}
            }
        }
        let confirm_at = if matches!(confirmation, Confirmation::Expired) {
            32_000_000
        } else {
            3_000_000
        };
        let mut confirmation_frame = None;
        for (command_id, now, text, line) in [
            (1, 1_000_000, greeting, None),
            (
                2,
                2_000_000,
                "promotion",
                Some("Do you want to be promoted for 20000 gold coins?"),
            ),
            (3, confirm_at, "yes", Some(expected)),
        ] {
            clock.set(base + now);
            let intent = encode_npc_talk_intent(&NpcTalkIntent {
                npc_actor: npc,
                text: text.into(),
            })
            .map_err(debug)?;
            let frame = encode_client_command(
                admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id,
                    command_type: COMMAND_TYPE_NPC_TALK_INTENT,
                    payload: &intent,
                },
            )
            .map_err(debug)?;
            write_frame(&mut peer, &frame).await?;
            if command_id == 3 && drop_reply {
                loop {
                    match read_frame(&mut peer).await {
                        Ok(frame) => {
                            let envelope = decode_wire_envelope(&frame)?;
                            assert_ne!(envelope.message_type(), MessageType::CommandResult);
                        }
                        Err(error) => {
                            assert!(matches!(
                                error,
                                oteryn_session::SessionError::Io(error)
                                    if error.kind() == std::io::ErrorKind::UnexpectedEof
                            ));
                            break;
                        }
                    }
                }
                assert_eq!(purse(h).await?, (1, 1, 1, 3));
                confirmation_frame = Some(frame);
                break;
            }
            let mut acknowledged = false;
            let mut conversation = None;
            while !acknowledged || conversation.is_none() {
                let frame = match read_frame(&mut peer).await {
                    Ok(frame) => frame,
                    Err(error) => {
                        let durable = purse(h).await?;
                        return Err(format!("NPC command {command_id} ({text:?}) ended before its reply: {error}; durable purchase state {durable:?}").into());
                    }
                };
                let envelope = decode_wire_envelope(&frame)?;
                match envelope.message_type() {
                    MessageType::CommandResult => {
                        let result = decode_command_result(envelope.payload()).map_err(debug)?;
                        assert_eq!(result.command_id, command_id);
                        assert_eq!(result.status, CommandStatus::Accepted);
                        assert_eq!(
                            decode_npc_intent_result(result.payload).map_err(debug)?,
                            NpcIntentDisposition::Ok,
                            "NPC talk command {command_id}, {text:?}",
                        );
                        acknowledged = true;
                    }
                    MessageType::StateDelta => {
                        let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                        if delta.domain_id == STATE_DOMAIN_NPC_CONVERSATION {
                            if command_id == 3 && expected == "You are now promoted." {
                                record("promotion-confirmed", delta.payload);
                            }
                            conversation =
                                Some(decode_npc_conversation(delta.payload).map_err(debug)?);
                        }
                    }
                    _ => {}
                }
            }
            if let Some(line) = line {
                assert_eq!(conversation.ok_or("NPC conversation reply")?.lines, [line]);
            }
            if command_id == 3 {
                if matches!(confirmation, Confirmation::ReplayConfirmed) {
                    write_frame(&mut peer, &frame).await?;
                    loop {
                        let response = read_frame(&mut peer).await?;
                        let envelope = decode_wire_envelope(&response)?;
                        assert_ne!(envelope.message_type(), MessageType::ProtocolError);
                        if envelope.message_type() == MessageType::CommandResult {
                            let reply = decode_command_result(envelope.payload())?;
                            assert_eq!(
                                (reply.command_id, reply.status),
                                (command_id, CommandStatus::DuplicateReplay)
                            );
                            assert_eq!(
                                decode_npc_intent_result(reply.payload)?,
                                NpcIntentDisposition::Ok
                            );
                            break;
                        }
                    }
                    assert_eq!(purse(h).await?, (1, 1, 1, 3));
                }
                confirmation_frame = Some(frame);
            }
        }
        peer.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(
            confirmation_frame.ok_or("original promotion confirmation frame")?,
        )
    };
    let (disconnected, result) = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    Ok((disconnected?, result?))
}
pub(super) async fn assert_old_generation_is_refused(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    old: AdmittedSession,
    purchase_frame: &[u8],
) -> TestResult {
    use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
    use crate::gameplay_transport::connection::ControlLossResult;
    use oteryn_protocol_oteryn::npc_service::COMMAND_TYPE_NPC_TALK_INTENT;
    use oteryn_protocol_oteryn::{
        FoundationProtocolError, MessageType, decode_protocol_error, decode_wire_envelope,
    };
    use oteryn_session::{read_frame, write_frame};
    use std::time::Duration;

    super::maintain_ready(owner.root).await?;
    assert_eq!(
        owner
            .lose_control_for_cause(old, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    super::maintain_ready(owner.root).await?;
    let resumed = resume_same_session(
        owner,
        old.game_session_id,
        &RecoverySource::token(96)?,
        96,
        old.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    assert_eq!(resumed.game_session_id, old.game_session_id);
    assert_eq!(
        resumed.continuity.connection_generation,
        old.continuity.connection_generation + 1
    );
    let original = decode_wire_envelope(purchase_frame)?;
    let purchase = original.client_command(original.connection_generation())?;
    assert_eq!(purchase.command_type, COMMAND_TYPE_NPC_TALK_INTENT);
    assert_eq!(purchase.command_id, 3);
    assert!(original.connection_generation() < resumed.continuity.connection_generation);
    let (mut server, mut peer) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async {
        loop {
            let frame = read_frame(&mut peer).await?;
            if decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        write_frame(&mut peer, purchase_frame).await?;
        let frame = read_frame(&mut peer).await?;
        let reply = decode_wire_envelope(&frame)?;
        assert_eq!(reply.message_type(), MessageType::ProtocolError);
        assert_eq!(
            decode_protocol_error(reply.payload())?.error_code,
            FoundationProtocolError::StaleConnectionGeneration.code()
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (_, result) = tokio::time::timeout(
        Duration::from_secs(15),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    result
}
//! Shared promotion socket driver for P20 PostgreSQL cases.
use super::TestResult;
use super::fixture::{Harness, debug, id};
use super::srx3_native_source_cast_fixtures::NativeOwnerClock;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, IDLE_LIVENESS, serve_admitted,
};
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use tokio::io::AsyncWriteExt;

pub(super) async fn purse(h: &Harness) -> TestResult<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_promotions),
                (SELECT count(*) FROM game_character_npc_purchase_receipts),
                (SELECT count(*) FROM game_item_fee_burns),
                (SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid)"
    ).bind(id(71).as_slice()).fetch_one(&h.pool).await?)
}

pub(super) enum Confirmation {
    Current,
    Expired,
    DropReply,
}

pub(super) fn record(label: &str, payload: &[u8]) {
    if std::env::var_os("OTERYN_P20_RECORD").is_some() {
        println!("P20_RECORD {label} {payload:?}");
    }
}

pub(super) async fn assert_promotion_dialogue(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    npc: EntityRef,
    greeting: &str,
    confirmation: Confirmation,
    expected: &str,
) -> TestResult<AdmittedSession> {
    use oteryn_protocol_oteryn::npc_service::{
        COMMAND_TYPE_NPC_TALK_INTENT, STATE_DOMAIN_NPC_CONVERSATION, decode_npc_conversation,
        decode_npc_intent_result, encode_npc_talk_intent,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, decode_command_result,
        decode_snapshot_chunk, decode_state_delta, decode_wire_envelope, encode_client_command,
    };
    use oteryn_session::{read_frame, write_frame};

    let clock = NativeOwnerClock::new(owner);
    let base = owner.owner_now().get();
    let (mut server, mut peer) = tokio::io::duplex(1 << 20);
    let serving = async move {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        match end {
            ConnectionEnd::AdmittedThenDisconnected(session) => Ok(session),
            otherwise => Err(format!("promotion connection ended as {otherwise:?}")),
        }
    };
    let driving = async {
        loop {
            let frame = read_frame(&mut peer).await?;
            let envelope = decode_wire_envelope(&frame)?;
            match envelope.message_type() {
                MessageType::SnapshotCommit => break,
                MessageType::SnapshotChunk => {
                    for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                        if domain.domain_id == 1 {
                            record("current-spawn", domain.payload);
                        }
                    }
                }
                _ => {}
            }
        }
        let confirm_at = if matches!(confirmation, Confirmation::Expired) {
            32_000_000
        } else {
            3_000_000
        };
        for (command_id, now, text, line) in [
            (1, 1_000_000, greeting, None),
            (
                2,
                2_000_000,
                "promotion",
                Some("Do you want to be promoted for 20000 gold coins?"),
            ),
            (3, confirm_at, "yes", Some(expected)),
        ] {
            clock.set(base + now);
            let intent = encode_npc_talk_intent(&NpcTalkIntent {
                npc_actor: npc,
                text: text.into(),
            })
            .map_err(debug)?;
            let frame = encode_client_command(
                admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id,
                    command_type: COMMAND_TYPE_NPC_TALK_INTENT,
                    payload: &intent,
                },
            )
            .map_err(debug)?;
            write_frame(&mut peer, &frame).await?;
            if command_id == 3 && matches!(confirmation, Confirmation::DropReply) {
                // Keep the transport live until PostgreSQL records the purchase, then
                // close it without reading the confirmation or acknowledging its sequence.
                while purse(h).await? == (0, 0, 0, 5) {
                    tokio::task::yield_now().await;
                }
                assert_eq!(purse(h).await?, (1, 1, 1, 3));
                break;
            }
            let mut acknowledged = false;
            let mut conversation = None;
            while !acknowledged || conversation.is_none() {
                let frame = match read_frame(&mut peer).await {
                    Ok(frame) => frame,
                    Err(error) => {
                        let durable = purse(h).await?;
                        return Err(format!("NPC command {command_id} ({text:?}) ended before its reply: {error}; durable purchase state {durable:?}").into());
                    }
                };
                let envelope = decode_wire_envelope(&frame)?;
                match envelope.message_type() {
                    MessageType::CommandResult => {
                        let result = decode_command_result(envelope.payload()).map_err(debug)?;
                        assert_eq!(result.command_id, command_id);
                        assert_eq!(result.status, CommandStatus::Accepted);
                        assert_eq!(
                            decode_npc_intent_result(result.payload).map_err(debug)?,
                            NpcIntentDisposition::Ok,
                            "NPC talk command {command_id}, {text:?}",
                        );
                        acknowledged = true;
                    }
                    MessageType::StateDelta => {
                        let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                        if delta.domain_id == STATE_DOMAIN_NPC_CONVERSATION {
                            if command_id == 3 && expected == "You are now promoted." {
                                record("promotion-confirmed", delta.payload);
                            }
                            conversation =
                                Some(decode_npc_conversation(delta.payload).map_err(debug)?);
                        }
                    }
                    _ => {}
                }
            }
            if let Some(line) = line {
                assert_eq!(conversation.ok_or("NPC conversation reply")?.lines, [line]);
            }
        }
        peer.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (disconnected, result) = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    result?;
    Ok(disconnected?)
}
pub(super) async fn assert_old_generation_is_refused(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    old: AdmittedSession,
    npc: EntityRef,
) -> TestResult {
    use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
    use crate::gameplay_transport::connection::ControlLossResult;
    use oteryn_protocol_oteryn::npc_service::{
        COMMAND_TYPE_NPC_TALK_INTENT, encode_npc_talk_intent,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, FoundationProtocolError, MessageType, decode_protocol_error,
        decode_wire_envelope, encode_client_command,
    };
    use oteryn_session::{read_frame, write_frame};
    use std::time::Duration;

    super::maintain_ready(owner.root).await?;
    assert_eq!(
        owner
            .lose_control_for_cause(old, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    super::maintain_ready(owner.root).await?;
    let resumed = resume_same_session(
        owner,
        old.game_session_id,
        &RecoverySource::token(96)?,
        96,
        old.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    assert_eq!(resumed.game_session_id, old.game_session_id);
    assert_eq!(
        resumed.continuity.connection_generation,
        old.continuity.connection_generation + 1
    );
    let intent = encode_npc_talk_intent(&NpcTalkIntent {
        npc_actor: npc,
        text: "yes".into(),
    })
    .map_err(debug)?;
    let stale = encode_client_command(
        old.continuity.connection_generation,
        &ClientCommandValue {
            command_id: resumed.continuity.next_command_id,
            command_type: COMMAND_TYPE_NPC_TALK_INTENT,
            payload: &intent,
        },
    )?;
    let (mut server, mut peer) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async {
        loop {
            let frame = read_frame(&mut peer).await?;
            if decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        write_frame(&mut peer, &stale).await?;
        let frame = read_frame(&mut peer).await?;
        let reply = decode_wire_envelope(&frame)?;
        assert_eq!(reply.message_type(), MessageType::ProtocolError);
        assert_eq!(
            decode_protocol_error(reply.payload())?.error_code,
            FoundationProtocolError::StaleConnectionGeneration.code()
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (_, result) = tokio::time::timeout(
        Duration::from_secs(15),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    result
}
