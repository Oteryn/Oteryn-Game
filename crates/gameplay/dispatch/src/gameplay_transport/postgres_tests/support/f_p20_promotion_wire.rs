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

/// Give the fixture Character the same durable baseline the creation trigger writes.
pub(super) async fn seed_creation_vocation(h: &Harness, vocation: &str) -> TestResult {
    let character = id(41);
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_character_roots SET creation_vocation=$2 WHERE character_id=encode($1,'hex')::uuid")
        .bind(character.as_slice()).bind(vocation).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_character_build_state
            (character_id,vocation,magic_level,mana_spent,fist_level,fist_tries,
             club_level,club_tries,sword_level,sword_tries,axe_level,axe_tries,
             distance_level,distance_tries,shielding_level,shielding_tries,
             fishing_level,fishing_tries,committed_character_revision,last_build_occurrence_id)
         SELECT character_id,creation_vocation,0,0,10,0,10,0,10,0,10,0,10,0,10,0,10,0,1,character_id
         FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .execute(&mut *tx)
    .await?;
    let valid: bool =
        sqlx::query_scalar("SELECT game_character_creation_build_seed(encode($1,'hex')::uuid)")
            .bind(character.as_slice())
            .fetch_one(&mut *tx)
            .await?;
    assert!(
        valid,
        "fixture must present a valid creation vocation baseline"
    );
    tx.commit().await?;
    Ok(())
}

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
        ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_state_delta,
        decode_wire_envelope, encode_client_command,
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
            if decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit {
                break;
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
