use super::chat_world_fixture as world;
use super::fixture::{self, Harness, debug, id, run};
use super::house_transfer_fixtures::RecoverySource;
use super::party_membership_fixtures::read_live_frame;
use super::{Dependencies, TestResult, reset};
use crate::chat::relay::{RelayDestination, RelayKey, RelayKeyRing};
use crate::durability::admission_authority_guards::AdmissionGuardStore;
use crate::durability::guild_chat_fixture::uuid;
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
};
use crate::foundation::{AuthenticatedTransportRefV1, CharacterId, GameSessionId};
use crate::gameplay_transport::{
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    chat_relay::ChatRelay,
    connection::{
        ConnectionEnd, ConnectionIdentifiers, FreshAdmissionAuthority, IDLE_LIVENESS, admit_frame,
        serve_admitted,
    },
    tcp_tls::write_frame,
};
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::{
    ClientBootstrapValue, ClientCommandValue, CommandStatus, MessageType,
    chat::{self, ChatLine},
    decode_command_result, decode_state_delta, decode_wire_envelope, encode_client_bootstrap,
    encode_client_command, logout, vip,
    vip_presence::{self as presence, PresenceEntry, Status},
};
use std::{sync::Arc, time::Duration};
use tokio::io::{AsyncWriteExt, DuplexStream};

#[test]
fn fresh_login_and_terminal_logout_announce_to_the_consented_vip_observer() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| run(scenario).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "VIP presence thread panicked")??;
    Ok(())
}

struct LoginIdentifiers;

impl ConnectionIdentifiers for LoginIdentifiers {
    fn game_session_id(&self) -> Option<GameSessionId> {
        GameSessionId::decode(&id(91)).ok()
    }

    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        AuthenticatedTransportRefV1::decode(&[91; 16]).ok()
    }
}

async fn scenario(admin: String) -> TestResult {
    reset();
    let h = Harness::create_with_admission_seed(admin, "s04a_presence_wire", true, false).await?;
    let result = exercise(&h).await;
    h.cleanup().await?;
    result?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED fresh_login_and_terminal_logout_announce_to_the_consented_vip_observer"
    );
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    let source = RecoverySource::start(h).await?;
    let now = world::clock(h).await?;
    let mut runtime = super::fresh_fixture::fresh::Source::new(now)?;
    runtime
        .rows
        .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    let publication = AdmissionAuthorityPublicationV1::prepare(&runtime, now).map_err(debug)?;
    h.root
        .publish_runtime_readiness(&h.node, &publication)
        .await
        .map_err(debug)?;

    // The shared second-node fixture advances an existing test signing publication.
    // Bootstrap that trust through its owner while the login target remains offline.
    let now = world::clock(h).await?;
    let mut trust = super::fresh_fixture::fresh::Source::new(now)?;
    trust
        .rows
        .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::SigningTrust { .. }));
    let signing = AdmissionAuthorityPublicationV1::prepare(&trust, now).map_err(debug)?;
    AdmissionGuardStore::from_root(h.root.clone())
        .publish(&signing)
        .await?;

    let (node, observer_deps) = world::admit_second_node(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let observer_root = h.independent_root()?;
    assert!(observer_root.maintain_ready_once().await?);
    let observer_authority = observer_root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let observer = observer_deps.owner_from(&observer_root, &node, &observer_authority);
    observer_deps.initialize(&observer).await;
    let mut observer_admitted = observer_deps.admitted;
    observer_admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[6, 7, 43, 258, chat::CAPABILITY_CHAT_SYSTEM_MESSAGE_V1],
    )
    .ok_or("VIP presence capability selection")?;

    let target_deps = Dependencies::new()?;
    let mut target = target_deps.owner(h, &authority);
    target.evidence = &source.evidence;
    let ring = RelayKeyRing::new(vec![RelayKey::new(1, 0, [37; 32])]).map_err(debug)?;
    let options = h.root.chat_relay_connect_options().ok_or("relay options")?;
    let relay = Arc::new(ChatRelay::new(ring.clone(), id(42), options.clone()).map_err(debug)?);
    let expired_sender = ChatRelay::new(ring, id(42), options).map_err(debug)?;
    // One live World listener is enough for this fixture. Both owners send via PostgreSQL.
    observer.states.chat.install_relay(relay.clone());
    target.states.chat.install_relay(relay.clone());
    let stop = CancellationToken::new();
    let listener = relay.run(&observer.states.chat, &stop);
    let driving = async {
        while !relay.is_ready() {
            tokio::task::yield_now().await;
        }
        // The observer has previously received consent, while the target has no active lease.
        // Crystal 201189f8 src/creatures/players/vip/player_vip.cpp:49-66 gives the login/logout
        // notification behavior. VIP0 additionally requires current consent and visibility.
        let observer_account = uuid(id(world::RECIPIENT_ACCOUNT));
        let observer_character = uuid(id(world::RECIPIENT));
        let target_character = uuid(id(41));
        let world_id = uuid(id(42));
        let mut tx = h.pool.begin().await?;
        sqlx::query("INSERT INTO game_vip_lists(account_id,world_id,next_entry_no) VALUES($1::uuid,$2::uuid,2)")
            .bind(&observer_account).bind(&world_id).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_vip_entries(account_id,world_id,character_id,entry_no,notify) VALUES($1::uuid,$2::uuid,$3::uuid,1,true)")
            .bind(&observer_account).bind(&world_id).bind(&target_character).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_vip_consents(account_id,world_id,inviter_character_id,character_id,consent,invite_expires_at) VALUES($1::uuid,$2::uuid,$3::uuid,$4::uuid,2,clock_timestamp() + interval '1 day')")
            .bind(&observer_account).bind(&world_id).bind(&observer_character).bind(&target_character)
            .execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_vip_group_members(account_id,world_id,character_id,group_no) VALUES($1::uuid,$2::uuid,$3::uuid,1)")
            .bind(&observer_account).bind(&world_id).bind(&target_character).execute(&mut *tx).await?;
        tx.commit().await?;

        let (mut observer_server, mut watcher) = tokio::io::duplex(1 << 20);
        let serving_observer = async {
            serve_admitted(
                &mut observer_server,
                observer_admitted,
                &observer,
                IDLE_LIVENESS,
            )
            .await
        };
        let acting = async {
            let offline = next_presence(&mut watcher, Status::Offline).await?;
            assert_eq!(
                (offline.entry, offline.name.as_str(), offline.announce),
                (1, "Fixture Hero", false)
            );

            let token = RecoverySource::fresh_token(91)?;
            let bootstrap = encode_client_bootstrap(&ClientBootstrapValue {
                schema_revision: 1,
                character_id: CharacterId::decode(&id(41)).map_err(debug)?,
                admission_material: token.as_bytes(),
                client_build_id: "s04a-presence-wire",
                supported_capabilities: &[6, 21],
            })
            .map_err(debug)?;
            let (mut target_server, mut peer) = tokio::io::duplex(1 << 20);
            let admitted = Box::pin(admit_frame(
                &mut target_server,
                &bootstrap,
                &target,
                &LoginIdentifiers,
            ))
            .await
            .map_err(debug)?;
            let serving_target = async {
                serve_admitted(&mut target_server, admitted, &target, IDLE_LIVENESS).await
            };
            let actions = async {
                loop {
                    let frame = read_live_frame(&mut peer, 1).await?;
                    if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                        == MessageType::SnapshotCommit
                    {
                        break;
                    }
                }
                let online = next_presence(&mut watcher, Status::Online).await?;
                assert_eq!(online.entry, 1);
                assert!(online.announce);
                assert_eq!(online.confirmed_for_ms, presence::CONFIRMED_FOR_MS);
                assert_eq!(
                    next_system_alert(&mut watcher).await?,
                    "Fixture Hero has logged in."
                );
                let target_id = CharacterId::decode(&id(41)).map_err(debug)?;
                publish_hint(&relay, target_id, true).await?;
                let repeated = next_presence(&mut watcher, Status::Online).await?;
                assert!(!repeated.announce, "a second login hint must not announce");
                // This synthetic entry room advertises logout but only the bundle offer
                // advertises VIP. Drive privacy through the same fenced owner used by VIP routing.
                let mut privacy_session = admitted;
                privacy_session.continuity.selected_capabilities =
                    SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[6, 43])
                        .ok_or("VIP privacy offer")?;
                for (first_id, preferences, status) in [
                    (100, &[2][..], Status::Offline),
                    (101, &[1, 2][..], Status::Offline),
                    (103, &[1][..], Status::Online),
                    (104, &[2, 1, 2][..], Status::Offline),
                    (107, &[1][..], Status::Online),
                ] {
                    for (offset, visibility) in preferences.iter().copied().enumerate() {
                        // This direct call bypasses the live loop, which repeats a command that
                        // met a busy holder (9 before the write, 10 at its checkout). The same
                        // command is repeated for 5 s; a lasting refusal still fails the case.
                        let until = tokio::time::Instant::now() + Duration::from_secs(5);
                        let code = loop {
                            let bytes = target
                                .vip_command(
                                    privacy_session,
                                    first_id + u64::try_from(offset)?,
                                    49,
                                    &[8, 11, 16, visibility],
                                )
                                .await
                                .ok_or("privacy command result")?;
                            let code = vip::decode_result(&bytes).map_err(debug)?.code;
                            if !matches!(code, 9 | 10) || tokio::time::Instant::now() >= until {
                                break code;
                            }
                            tokio::time::sleep(Duration::from_millis(20)).await;
                        };
                        assert_eq!(code, 1);
                    }
                    // The expired, authenticated online envelope precedes a fresh notification
                    // on the same PostgreSQL channel. The fresh envelope forces a fenced read.
                    let db_micros: i64 = sqlx::query_scalar(
                        "SELECT (extract(epoch FROM clock_timestamp()) * 1000000)::bigint",
                    )
                    .fetch_one(&h.pool)
                    .await?;
                    expired_sender.force_ready(
                        u64::try_from(db_micros)? - 2 * crate::chat::relay::FRESHNESS_MICROS,
                    );
                    let target_id = CharacterId::decode(&id(41)).map_err(debug)?;
                    publish_hint(&expired_sender, target_id, true).await?;
                    publish_hint(&relay, target_id, status == Status::Online).await?;
                    let observed = next_presence(&mut watcher, status).await?;
                    assert!(!observed.announce);
                    // The observer's own cadence shares this holder: a busy one is asked again.
                    let rows = loop {
                        match observer_root
                            .read_current_vip_presence(
                                &observer_authority,
                                &node,
                                observer_admitted.item_fence.ok_or("observer item fence")?,
                            )
                            .await
                        {
                            Err(error) if error.is_holder_unavailable() => {
                                tokio::time::sleep(Duration::from_millis(20)).await;
                            }
                            rows => break rows?,
                        }
                    };
                    assert_eq!(rows[0].status, status);
                    if status == Status::Offline {
                        assert_eq!((observed.confirmed_for_ms, observed.channel), (0, None));
                    }
                }
                let reply = command(
                    &mut peer,
                    admitted.continuity.next_command_id,
                    logout::COMMAND_TYPE_LOGOUT_INTENT,
                    &[],
                )
                .await?;
                assert_eq!(
                    logout::decode_logout_result(&reply).map_err(debug)?,
                    logout::LogoutResult::Accepted
                );
                let offline = next_presence(&mut watcher, Status::Offline).await?;
                assert!(offline.announce);
                assert_eq!(
                    next_system_alert(&mut watcher).await?,
                    "Fixture Hero has logged out."
                );
                let state: i16 = sqlx::query_scalar("SELECT session_state FROM game_durability_reconnect_sessions WHERE game_session_id=$1::uuid")
                    .bind(uuid(id(91))).fetch_one(&h.pool).await?;
                assert_eq!(state, 3);
                Ok::<(), Box<dyn std::error::Error>>(())
            };
            let (ended, result) = fixture::join_two(serving_target, actions).await;
            result?;
            assert!(matches!(ended, ConnectionEnd::AdmittedThenLoggedOut(_)));
            capture_group_changes(&mut watcher, observer_admitted.continuity.next_command_id)
                .await?;
            watcher.shutdown().await?;
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (ended, result) = fixture::join_two(serving_observer, acting).await;
        result?;
        assert!(matches!(ended, ConnectionEnd::AdmittedThenDisconnected(_)));
        stop.cancel();
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    tokio::time::timeout(Duration::from_secs(60), async {
        tokio::select! {
            result = driving => result,
            () = listener => Err("observer relay exited".into()),
        }
    })
    .await?
}

async fn publish_hint(relay: &ChatRelay, target: CharacterId, online: bool) -> TestResult {
    relay
        .send(
            RelayDestination::Presence { target, online },
            crate::domain::character_name::CharacterName::parse("Game").map_err(debug)?,
            crate::chat::ChatText::parse("presence").map_err(debug)?,
        )
        .await
        .map_err(debug)
}

async fn next_system_alert(client: &mut DuplexStream) -> TestResult<String> {
    loop {
        let frame = read_live_frame(client, 1).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
            if let Some(text) = vip_alert(&delta)? {
                return Ok(text);
            }
        }
    }
}

fn vip_alert(delta: &oteryn_protocol_oteryn::StateDeltaView<'_>) -> TestResult<Option<String>> {
    if delta.domain_id == chat::STATE_DOMAIN_CHAT
        && delta.delta_type == chat::DELTA_TYPE_CHAT_LINE_V1
        && let ChatLine::System { text } = chat::decode_chat_line(delta.payload).map_err(debug)?
        && (text == "Fixture Hero has logged in." || text == "Fixture Hero has logged out.")
    {
        return Ok(Some(text));
    }
    Ok(None)
}

async fn next_presence(client: &mut DuplexStream, status: Status) -> TestResult<PresenceEntry> {
    loop {
        let frame = read_live_frame(client, 1).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
            assert_eq!(vip_alert(&delta)?, None, "unexpected repeated VIP alert");
            if delta.domain_id == chat::STATE_DOMAIN_CHAT
                && delta.delta_type == presence::DELTA_TYPE_VIP_PRESENCE_V1
            {
                let batch = presence::decode(delta.payload).map_err(debug)?;
                assert_eq!(batch.entries.len(), 1);
                let entry = batch
                    .entries
                    .into_iter()
                    .next()
                    .ok_or("VIP presence entry")?;
                assert_eq!(entry.status, status);
                if std::env::var_os("OTERYN_TEST_S04A_CAPTURE").is_some() {
                    eprintln!(
                        "S04A_WIRE presence_{status:?}_{} {:?}",
                        entry.announce, delta.payload
                    );
                }
                return Ok(entry);
            }
        }
    }
}

async fn capture_group_changes(client: &mut DuplexStream, mut command_id: u64) -> TestResult {
    for (label, group, notify) in [
        ("before_edit", 1, true),
        ("after_edit", 3, false),
        ("notify_enabled", 3, true),
    ] {
        if label != "before_edit" {
            let edit = [8, 3, 16, 1, 26, 0, 32, 0, 40, u8::from(notify), 48, group];
            let response = command(client, command_id, 48, &edit).await?;
            assert_eq!(vip::decode_result(&response).map_err(debug)?.code, 1);
            command_id += 1;
        }
        let response = command(client, command_id, 50, &[8, 12]).await?;
        command_id += 1;
        let response_view = vip::decode_result(&response).map_err(debug)?;
        assert_eq!(response_view.code, 1);
        let view: serde_json::Value = serde_json::from_str(&response_view.view)?;
        assert_eq!(view["entries"][0]["name"], "Fixture Hero");
        assert_eq!(view["entries"][0]["notify"], notify);
        assert_eq!(view["entries"][0]["groups"], serde_json::json!([group]));
        if std::env::var_os("OTERYN_TEST_S04A_CAPTURE").is_some() {
            eprintln!("S04A_WIRE {label} {response:?}");
        }
    }
    Ok(())
}

async fn command(
    client: &mut DuplexStream,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let frame = encode_client_command(
        1,
        &ClientCommandValue {
            command_id,
            command_type,
            payload,
        },
    )
    .map_err(debug)?;
    write_frame(client, &frame).await?;
    loop {
        let frame = read_live_frame(client, 1).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(
                (result.command_id, result.status),
                (command_id, CommandStatus::Accepted)
            );
            return Ok(result.payload.to_vec());
        }
    }
}
