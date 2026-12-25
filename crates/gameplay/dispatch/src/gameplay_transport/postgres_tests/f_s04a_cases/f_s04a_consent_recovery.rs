use super::chat_world_fixture as world;
use super::fixture::{self, Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
use super::party_membership_fixtures::read_live_frame;
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::chat::relay::{RelayKey, RelayKeyRing};
use crate::domain::premium::PremiumStatus;
use crate::durability::{guild_chat_fixture::uuid, vip::VipPrepared};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    chat_relay::ChatRelay,
    connection::{
        AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome,
        FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
    },
    tcp_tls::write_frame,
};
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_wire_envelope,
    encode_client_command, vip,
    vip_presence::{self as presence, PresenceEntry, Status},
};
use std::{sync::Arc, time::Duration};
use tokio::io::{AsyncWriteExt, DuplexStream};

#[test]
fn lost_vip_consent_ack_replays_once_and_fences_the_previous_writer() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| run(scenario).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "VIP consent recovery thread panicked")??;
    Ok(())
}

async fn scenario(admin: String) -> TestResult {
    reset();
    let h =
        Harness::create_with_admission_seed(admin, "s04a_consent_recovery", true, false).await?;
    let result = tokio::time::timeout(Duration::from_secs(45), exercise(&h)).await;
    h.cleanup().await?;
    result??;
    eprintln!(
        "POSTGRES_CASE_COMPLETED lost_vip_consent_ack_replays_once_and_fences_the_previous_writer"
    );
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let (node, dependencies) = world::admit_second_node(h).await?;
    let root = h.independent_root()?;
    assert!(root.maintain_ready_once().await?);
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = root.open_character_authority(&seal).await.map_err(debug)?;
    let observer = dependencies.owner_from(&root, &node, &authority);
    dependencies.initialize(&observer).await;
    let mut watching = dependencies.admitted;
    watching.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[6, 7, 43, 258])
            .ok_or("VIP observer selection")?;
    let keys = RelayKeyRing::new(vec![RelayKey::new(1, 0, [37; 32])]).map_err(debug)?;
    let options = root
        .chat_relay_connect_options()
        .ok_or("VIP observer relay options")?;
    let relay = Arc::new(ChatRelay::new(keys, id(42), options).map_err(debug)?);
    observer.states.chat.install_relay(relay.clone());
    let stop = CancellationToken::new();
    let scenario = async {
        while !relay.is_ready() {
            tokio::task::yield_now().await;
        }
        replay_consent(h, &observer, watching).await
    };
    tokio::select! {
        result = scenario => result,
        () = relay.run(&observer.states.chat, &stop) => Err("VIP observer relay exited".into()),
    }
}

async fn replay_consent(
    h: &Harness,
    observer: &ComposedFreshAdmission<'_, '_, '_>,
    watching: AdmittedSession,
) -> TestResult {
    let source = RecoverySource::start(h).await?;
    let inviter = id(world::RECIPIENT);
    let inviter_account = id(world::RECIPIENT_ACCOUNT);
    let mut tx = h.pool.begin().await?;
    sqlx::query(
        "INSERT INTO game_vip_lists(account_id,world_id,next_entry_no) VALUES($1::uuid,$2::uuid,2)",
    )
    .bind(uuid(inviter_account))
    .bind(uuid(id(42)))
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_vip_entries(account_id,world_id,character_id,entry_no,notify) VALUES($1::uuid,$2::uuid,$3::uuid,1,true)")
        .bind(uuid(inviter_account)).bind(uuid(id(42))).bind(uuid(id(41))).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_vip_consents(account_id,world_id,inviter_character_id,character_id,consent,invite_expires_at) VALUES($1::uuid,$2::uuid,$3::uuid,$4::uuid,1,clock_timestamp()+interval '1 day')")
        .bind(uuid(inviter_account)).bind(uuid(id(42))).bind(uuid(inviter)).bind(uuid(id(41))).execute(&mut *tx).await?;
    tx.commit().await?;
    let pending = observe(observer, watching).await?;
    assert_eq!(
        (pending.status, pending.announce),
        (Status::Unconfirmed, false)
    );

    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let mut old_owner = deps.owner(h, &authority);
    old_owner.evidence = &source.evidence;
    deps.initialize(&old_owner).await;
    old_owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut old = deps.admitted;
    old.first_entry = FirstEntryOutcome::Positioned;
    let mut fence = fixture::fence(1)?.item_fence();
    fence.character_lease_generation = 2;
    old.item_fence = Some(fence);
    old.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[43])
            .ok_or("VIP selection")?;
    let first = old.continuity.next_command_id;
    let consent_id = first + 1;
    let session = uuid(*old.game_session_id.as_bytes());

    let (mut server, mut peer) = tokio::io::duplex(128 * 1024);
    let serving = async { serve_admitted(&mut server, old, &old_owner, IDLE_LIVENESS).await };
    let client = async move {
        snapshot(&mut peer, 1).await?;
        submit(&mut peer, 1, first, 50, &[8, 12]).await?;
        let (status, query) = reply(&mut peer, 1, first).await?;
        assert_eq!((status, query.code), (CommandStatus::Accepted, 1));
        let view: serde_json::Value = serde_json::from_str(&query.view)?;
        assert_eq!(view["consents"][0]["name"], world::RECIPIENT_NAME);
        let handle = view["consents"][0]["handle"]
            .as_u64()
            .ok_or("consent handle")?;
        let (kind, payload) = vip::encode_request(&vip::Request {
            operation: vip::Operation::Accept,
            number: handle,
            text: String::new(),
            icon: 0,
            notify: false,
            groups: Vec::new(),
        })
        .map_err(debug)?;
        submit(&mut peer, 1, consent_id, kind, &payload).await?;
        let receipt = loop {
            let stored: Option<serde_json::Value> = sqlx::query_scalar("SELECT result FROM game_vip_command_receipts WHERE game_session_id=$1::uuid AND command_id=$2::text::numeric")
                .bind(&session).bind(consent_id.to_string()).fetch_optional(&h.pool).await?;
            if let Some(stored) = stored {
                break stored;
            }
            tokio::task::yield_now().await;
        };
        assert_eq!(receipt["code"], 1);
        // Close without reading the successful command's reply.
        peer.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>((kind, payload, receipt))
    };
    let (end, result) = fixture::join_two(serving, client).await;
    let (kind, payload, stored) = result?;
    let accepted = observe(observer, watching).await?;
    assert_eq!(
        (accepted.status, accepted.announce),
        (Status::Online, false)
    );
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("old consent transport: {end:?}").into());
    };

    // Keep a real write prepared under generation one across the replacement.
    let pending = h
        .root
        .prepare_vip(
            &authority,
            &h.node,
            lost.item_fence.ok_or("old VIP writer fence")?,
            consent_id + 1,
            vip::Request {
                operation: vip::Operation::Status,
                number: 2,
                text: String::new(),
                icon: 0,
                notify: false,
                groups: Vec::new(),
            },
        )
        .await?;
    let VipPrepared::Fresh(pending) = pending else {
        return Err("the current generation could not prepare the VIP write".into());
    };

    assert_eq!(
        old_owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let token = RecoverySource::token(92)?;
    let resumed = resume_same_session(&old_owner, lost.game_session_id, &token, 92, &[43]).await?;
    assert_eq!(resumed.continuity.connection_generation, 2);
    assert_eq!(resumed.continuity.next_command_id, consent_id + 1);

    assert_eq!(
        pending.commit(PremiumStatus::NotCurrent, None).await?,
        serde_json::json!({"code": 10, "revision": 0, "number": 0, "wait": 0})
    );
    // A new command presented by the old connection is also fenced before writing.
    let stale = old_owner
        .vip_command(lost, consent_id + 1, 49, &[8, 11, 16, 2])
        .await
        .ok_or("stale generation response")?;
    assert_eq!(vip::decode_result(&stale).map_err(debug)?.code, 10);
    let (mut server, mut peer) = tokio::io::duplex(128 * 1024);
    let serving = async { serve_admitted(&mut server, resumed, &old_owner, IDLE_LIVENESS).await };
    let replay = async move {
        snapshot(&mut peer, 2).await?;
        submit(&mut peer, 2, consent_id, kind, &payload).await?;
        let (status, replayed) = reply(&mut peer, 2, consent_id).await?;
        assert_eq!((status, replayed.code), (CommandStatus::DuplicateReplay, 1));
        assert_eq!(serde_json::json!(replayed.revision), stored["revision"]);
        assert_eq!(serde_json::json!(replayed.number), stored["number"]);
        assert_eq!((replayed.wait, replayed.view.as_str()), (0, ""));
        peer.shutdown().await?;
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let (_, result) = fixture::join_two(serving, replay).await;
    result?;
    let durable: (i64, i64, i16, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_vip_consents WHERE consent=2),
                (SELECT count(*) FROM game_vip_command_receipts WHERE result->>'code'='1'),
                vip_status, vip_consent_revision
         FROM game_character_social_settings WHERE character_id=$1::uuid",
    )
    .bind(uuid(id(41)))
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(durable, (1, 1, 1, 1));
    let after = observe(observer, watching).await?;
    assert_eq!(
        after, accepted,
        "consent replay must not generate a presence alert"
    );
    Ok(())
}

async fn observe(
    observer: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<PresenceEntry> {
    observer.states.chat.vip.invalidate();
    let delta = observer
        .vip_presence_refresh(admitted)
        .await
        .ok_or("VIP presence observation")?;
    let batch = presence::decode(&delta).map_err(debug)?;
    assert_eq!(batch.entries.len(), 1);
    batch
        .entries
        .into_iter()
        .next()
        .ok_or_else(|| "VIP observer entry".into())
}

async fn snapshot(client: &mut DuplexStream, generation: u64) -> TestResult {
    loop {
        let frame = read_live_frame(client, generation).await?;
        if decode_wire_envelope(&frame).map_err(debug)?.message_type()
            == MessageType::SnapshotCommit
        {
            return Ok(());
        }
    }
}

async fn submit(
    client: &mut DuplexStream,
    generation: u64,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> TestResult {
    let frame = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id,
            command_type,
            payload,
        },
    )
    .map_err(debug)?;
    write_frame(client, &frame).await?;
    Ok(())
}

async fn reply(
    client: &mut DuplexStream,
    generation: u64,
    command_id: u64,
) -> TestResult<(CommandStatus, vip::ResultView)> {
    loop {
        let bytes = read_live_frame(client, generation).await?;
        let frame = decode_wire_envelope(&bytes).map_err(debug)?;
        if frame.message_type() == MessageType::CommandResult {
            assert_eq!(frame.connection_generation(), generation);
            let reply = decode_command_result(frame.payload()).map_err(debug)?;
            assert_eq!(reply.command_id, command_id);
            return Ok((
                reply.status,
                vip::decode_result(reply.payload).map_err(debug)?,
            ));
        }
    }
}
