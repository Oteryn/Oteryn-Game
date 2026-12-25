use super::fixture::{Harness, debug, id, join_two, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{MessageType, decode_wire_envelope};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::chat::{self, ChatDisposition, ChatIntent, ChatIntentResult, ChatRoom};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
};
use std::{sync::Arc, time::Duration};
use tokio::io::AsyncWriteExt;

#[test]
fn public_room_open_waits_for_shared_holder_postgres() -> TestResult {
    public_room_open("public_room_open_busy", ChatDisposition::Ok)
}

#[test]
fn public_room_open_query_failure_is_unavailable_postgres() -> TestResult {
    public_room_open(
        "public_room_open_query_error",
        ChatDisposition::ChatUnavailable,
    )
}

fn public_room_open(case: &'static str, expected: ChatDisposition) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run(case, move || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, case, false, false).await?;
            let result = open_on_connection(&h, expected).await;
            h.cleanup().await?;
            result?;
            eprintln!("PUBLIC_ROOM_OPEN POSTGRES_CASE_COMPLETED {case}");
            Ok(())
        })
    })
}

async fn open_on_connection(h: &Harness, expected: ChatDisposition) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let owner = deps.owner(h, &authority);
    let mut session = deps.admitted;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session.game_session_id)
        .await?;
    session.item_fence = crate::gameplay_transport::item_fence_of(current);
    session.first_entry = FirstEntryOutcome::Positioned;
    session.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[6, 7, 80, 259])
            .ok_or("public channel capability selection")?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .bind_attacker_lease(
                deps.actor,
                session.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
    }
    owner.chat_admit(deps.actor, session.game_session_id).await;
    let ring = crate::chat::relay::RelayKeyRing::new(vec![crate::chat::relay::RelayKey::new(
        1, 0, [1; 32],
    )])
    .map_err(debug)?;
    let relay = crate::gameplay_transport::chat_relay::ChatRelay::new(
        ring,
        id(42),
        h.root.chat_relay_connect_options().ok_or("relay options")?,
    )
    .map_err(debug)?;
    owner.states.chat.install_relay(Arc::new(relay));

    let (mut server, mut client) = tokio::io::duplex(16_384);
    let serving = async {
        let end = serve_admitted(&mut server, session, &owner, IDLE_LIVENESS).await;
        let _ = server.shutdown().await;
        end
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
        for (offset, room) in [ChatRoom::World, ChatRoom::English, ChatRoom::Help]
            .into_iter()
            .enumerate()
        {
            let held = if room == ChatRoom::Help && expected == ChatDisposition::Ok {
                // Let any list projection from the preceding open finish first.
                tokio::time::timeout(Duration::from_secs(2), async {
                    loop {
                        let returned = h.root.holder_return_notification();
                        if h.root.is_ready() {
                            break;
                        }
                        returned.await;
                    }
                })
                .await?;
                assert!(
                    !h.root.has_ready_demand(),
                    "fixture already has pending holder demand"
                );
                Some(crate::gameplay_transport::fixture_checkout(
                    h.root.checkout_background_semantic_pass(),
                )?)
            } else {
                if room == ChatRoom::Help {
                    // This database is private to the test. Make the role SELECT fail in PostgreSQL.
                    sqlx::query("ALTER TABLE game_chat_roles RENAME TO unavailable_chat_roles")
                        .execute(&h.pool)
                        .await?;
                }
                None
            };
            let command_id = session.continuity.next_command_id + u64::try_from(offset)?;
            let payload = chat::encode_chat_intent(&ChatIntent::OpenRoom(room)).map_err(debug)?;
            let frame = encode_client_command(
                session.continuity.connection_generation,
                &ClientCommandValue {
                    command_id,
                    command_type: chat::COMMAND_TYPE_CHAT_INTENT,
                    payload: &payload,
                },
            )
            .map_err(debug)?;
            write_frame(&mut client, &frame).await?;
            if let Some(held) = held {
                // A checkout miss requests readiness. Keep the holder checked out until
                // the server has encountered the same contention as the qualification lane.
                tokio::time::timeout(Duration::from_secs(2), async {
                    while !h.root.has_ready_demand() {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            }
            let disposition = if room == ChatRoom::Help {
                expected
            } else {
                ChatDisposition::Ok
            };
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() != MessageType::CommandResult {
                    continue;
                }
                let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(reply.command_id, command_id);
                assert_eq!(reply.status, CommandStatus::Accepted, "{room:?}");
                let reply = chat::decode_chat_intent_result(reply.payload).map_err(debug)?;
                assert_eq!(
                    reply,
                    ChatIntentResult {
                        disposition,
                        wait_seconds: 0,
                    },
                    "{room:?}",
                );
                break;
            }
        }
        client.shutdown().await?;
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let (end, result) =
        tokio::time::timeout(Duration::from_secs(20), join_two(serving, driving)).await?;
    result?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    Ok(())
}
