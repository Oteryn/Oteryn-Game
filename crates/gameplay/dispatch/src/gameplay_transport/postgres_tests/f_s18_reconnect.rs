use super::death_ml_loss_composed_fixtures::production_generation_with_pin;
use super::e2e_eqp_wire::{
    disconnected, publish_loss, read_result, read_snapshot_body, send_command,
};
use super::fixture::{Harness, debug, id, join_two, run};
use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::foundation::{GameSessionId, WorldId};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{
        ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
    },
    tcp_tls::read_frame,
};
use chat::{ChatDisposition, ChatIntent, ChatIntentResult, ChatLine, ChatSpeechMode};
use oteryn_protocol_oteryn::{
    self as wire, CommandStatus, FoundationProtocolError, MessageType, chat,
};
use std::{sync::atomic::Ordering, time::Duration};
use tokio::io::{AsyncWriteExt, DuplexStream};

const CAPS: &[u32] = &[6, 7];
const LOST: &str = "Speech with its acknowledgement dropped";

#[test]
fn reconnect_replays_lost_speech_ack_without_fanout_or_limiter_charge_and_fences_stale_frames()
-> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        run(async |admin| {
            let harness = Harness::create_with_admission_seed(admin, "s18_reconnect", true, false).await?;
            let outcome = exercise(&harness).await;
            harness.cleanup().await?;
            outcome?;
            println!("POSTGRES_CASE_COMPLETED reconnect_replays_lost_speech_ack_without_fanout_or_limiter_charge_and_fences_stale_frames");
            Ok(())
        }).map_err(|error| error.to_string())
    })?.join().map_err(|_| "S18 reconnect case panicked")??;
    Ok(())
}

async fn exercise(harness: &Harness) -> TestResult {
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let recovery = RecoverySource::start(harness).await?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("active content generation")?;
    let frame = pin.frame_binding().digest();
    let room = pin.qualified_room().clone();
    let deps = Dependencies::with_content(
        pin.into_channel_pin(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut owner = deps.owner(harness, &authority);
    owner.active_generation = Some(active);
    owner.evidence = &recovery.evidence;
    owner.states.test_owner_time.store(1, Ordering::Relaxed);
    let mut admitted = deps.admitted;
    let (current, _) = super::FreshAdmissionStore::from_root(harness.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), CAPS)
            .ok_or("chat capabilities")?;
    let listener = {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        let session = GameSessionId::decode(&id(51)).map_err(debug)?;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        AdmittedSession {
            game_session_id: session,
            runtime_actor: Some(actor),
            item_fence: None,
            controller: None,
            ..admitted
        }
    };
    deps.initialize(&owner).await;
    owner
        .states
        .chat
        .admit(listener.game_session_id, "Listener", owner.owner_now());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(active.identity().server_artifact_digest().as_slice())
        .bind(active.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&harness.pool).await?;

    let ordinal = admitted.continuity.next_command_id;
    let (mut server, mut client) = tokio::io::duplex(64 * 1024);
    let sending = async {
        read_snapshot_body(&mut client, 1).await?;
        say(&mut client, 1, ordinal, LOST).await?;
        while owner
            .states
            .chat
            .peek_line(listener.game_session_id)
            .is_none()
        {
            tokio::task::yield_now().await;
        }
        // Drop the connection after the listener owns the line, leaving CommandResult unread.
        drop(client);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, sent) = tokio::time::timeout(
        Duration::from_secs(15),
        join_two(
            serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS),
            sending,
        ),
    )
    .await?;
    sent?;
    let lost = disconnected(end, "dropped chat acknowledgement")?;
    assert_eq!(lost.continuity.next_command_id, ordinal + 1);
    assert_heard(&owner, listener, LOST).await;
    publish_loss(&owner, lost).await?;
    let successor = resume_same_session(
        &owner,
        lost.game_session_id,
        &RecoverySource::token(98)?,
        98,
        CAPS,
    )
    .await?;
    assert_eq!(successor.continuity.connection_generation, 2);
    assert_eq!(successor.continuity.next_command_id, ordinal + 1);

    let (mut server, mut client) = tokio::io::duplex(64 * 1024);
    let driving = async {
        read_snapshot_body(&mut client, 2).await?;
        say(&mut client, 2, ordinal, LOST).await?;
        assert_eq!(
            result(&mut client, ordinal, CommandStatus::DuplicateReplay).await?,
            ChatIntentResult {
                disposition: ChatDisposition::Ok,
                wait_seconds: 0
            },
        );
        assert!(owner.chat_next_bound(listener, &mut 64).await.is_none());

        // This is the next command ordinal, but the frame is still from the disconnected transport.
        say(&mut client, 1, ordinal + 1, "stale pending speech").await?;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = wire::decode_wire_envelope(&frame)?;
            assert_ne!(envelope.message_type(), MessageType::CommandResult);
            if envelope.message_type() == MessageType::ProtocolError {
                break;
            }
        }
        assert!(owner.chat_next_bound(listener, &mut 64).await.is_none());
        assert!(owner.chat_next_bound(successor, &mut 64).await.is_none());
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, driven) = tokio::time::timeout(
        Duration::from_secs(15),
        join_two(
            serve_admitted(&mut server, successor, &owner, IDLE_LIVENESS),
            driving,
        ),
    )
    .await?;
    driven?;
    let ConnectionEnd::AdmittedThenClosed(
        successor,
        FoundationProtocolError::StaleConnectionGeneration,
    ) = end
    else {
        return Err(format!("stale speech ended with {end:?}").into());
    };
    assert_eq!(successor.continuity.next_command_id, ordinal + 1);

    let (mut server, mut client) = tokio::io::duplex(64 * 1024);
    let driving = async {
        read_snapshot_body(&mut client, 2).await?;
        // With owner time fixed, exactly three lines remain in the four-line bucket.
        for (offset, text) in [(1, "second line"), (2, "third line"), (3, "fourth line")] {
            say(&mut client, 2, ordinal + offset, text).await?;
            assert_eq!(
                result(&mut client, ordinal + offset, CommandStatus::Accepted).await?,
                ChatIntentResult {
                    disposition: ChatDisposition::Ok,
                    wait_seconds: 0
                }
            );
            assert_heard(&owner, listener, text).await;
        }
        say(&mut client, 2, ordinal + 4, "over budget").await?;
        assert_eq!(
            result(&mut client, ordinal + 4, CommandStatus::Accepted).await?,
            ChatIntentResult {
                disposition: ChatDisposition::Muted,
                wait_seconds: 5
            }
        );
        assert!(owner.chat_next_bound(listener, &mut 64).await.is_none());
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, driven) = tokio::time::timeout(
        Duration::from_secs(15),
        join_two(
            serve_admitted(&mut server, successor, &owner, IDLE_LIVENESS),
            driving,
        ),
    )
    .await?;
    driven?;
    assert_eq!(
        disconnected(end, "successor")?.continuity.next_command_id,
        ordinal + 5
    );
    Ok(())
}

async fn say(client: &mut DuplexStream, generation: u64, ordinal: u64, text: &str) -> TestResult {
    let payload = chat::encode_chat_intent(&ChatIntent::Say {
        mode: ChatSpeechMode::Say,
        text: text.into(),
    })
    .map_err(debug)?;
    send_command(
        client,
        generation,
        ordinal,
        chat::COMMAND_TYPE_CHAT_INTENT,
        &payload,
    )
    .await
}

async fn result(
    client: &mut DuplexStream,
    ordinal: u64,
    status: CommandStatus,
) -> TestResult<ChatIntentResult> {
    chat::decode_chat_intent_result(&read_result(client, 2, ordinal, status).await?).map_err(debug)
}

async fn assert_heard(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    listener: AdmittedSession,
    text: &str,
) {
    let line = owner.chat_next_bound(listener, &mut 64).await;
    assert!(
        matches!(line, Some(ChatLine::Local { mode: ChatSpeechMode::Say, text: heard, .. }) if heard == text)
    );
    owner.chat_delivered(listener.game_session_id).await;
    assert!(owner.chat_next_bound(listener, &mut 64).await.is_none());
}
