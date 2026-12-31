//! C10 soul and rest payload replay through the native session and play features.
use oteryn_client::play::{play_channel, run_session};
use oteryn_client_runtime::ClientRuntime;
use oteryn_client_ui::{rest_status::panel_text, spell_action_bar::vitals_text};
use oteryn_protocol_oteryn::{
    ChannelId, CommandStatus, DomainSnapshot, GameSessionId, MessageType, ServerAcceptedValue,
    WorldId, actor_spell, decode_snapshot_chunk, decode_wire_envelope, encode_command_result,
    encode_server_accepted, encode_single_chunk_snapshot, encode_state_delta, rest_status,
};
use oteryn_session::{Admission, CharacterId, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::{io::DuplexStream, sync::oneshot};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

// ActorVitalsV1 payload fixture: 150 HP, 55 MP, soul 98 → 99 → 100 → 97.
// The final delta spends three soul and 20 mana after leaving the resting tile.
const INITIAL_VITALS: &[u8] = &[8, 150, 1, 16, 150, 1, 24, 55, 32, 55, 40, 98];
const RISE: &[u8] = &[8, 150, 1, 16, 150, 1, 24, 55, 32, 55, 40, 99];
const MAXIMUM: &[u8] = &[8, 150, 1, 16, 150, 1, 24, 55, 32, 55, 40, 100];
const SPEND: &[u8] = &[8, 150, 1, 16, 150, 1, 24, 35, 32, 55, 40, 97];
const REST_ELIGIBLE: &[u8] = &[7, 7, 0, 0, 0, 0, 0, 0, 0, 2, 2];
const REST_OUTSIDE: &[u8] = &[0, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0];
const SUPPORTED: &[u32] = &[rest_status::CAPABILITY_REST_STATUS_V1];
const DEADLINE: Duration = Duration::from_secs(3);

fn id(last: u8) -> [u8; 16] {
    [
        1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, 4, 0x80, 0x5b, 0x3b, 0x11, 0x22, 0x33, 0x44, last,
    ]
}

async fn send_join(peer: &mut DuplexStream) -> TestResult {
    read_frame(peer).await?;
    write_frame(
        peer,
        &encode_server_accepted(&ServerAcceptedValue {
            game_session_id: GameSessionId::decode(&id(1))?,
            world_id: WorldId::decode(&id(2))?,
            channel_id: ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: SUPPORTED,
        })?,
    )
    .await?;
    // Reuse the recorded spatial and object domains for the mandatory startup state.
    let entry: serde_json::Value = serde_json::from_str(include_str!(
        "../../../crates/client-play/src/features/0016-quest-log/tests/wire-recorded.json"
    ))?;
    let mut core = Vec::new();
    for frame in entry["startup"].as_array().ok_or("startup recording")? {
        let frame: Vec<u8> = serde_json::from_value(frame.clone())?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::SnapshotChunk {
            let (_, domains) = decode_snapshot_chunk(envelope.payload())?;
            core.extend(
                domains
                    .iter()
                    .filter(|domain| matches!(domain.domain_id, 1 | 2))
                    .map(|domain| {
                        (
                            domain.domain_id,
                            domain.revision,
                            domain.snapshot_type,
                            domain.payload.to_vec(),
                        )
                    }),
            );
        }
    }
    assert_eq!(core.len(), 2);
    let mut snapshots: Vec<_> = core
        .iter()
        .map(
            |(domain, revision, snapshot_type, payload)| DomainSnapshot {
                domain_id: *domain,
                revision: *revision,
                snapshot_type: *snapshot_type,
                payload,
            },
        )
        .collect();
    snapshots.push(DomainSnapshot {
        domain_id: actor_spell::STATE_DOMAIN_ACTOR_VITALS,
        revision: 1,
        snapshot_type: actor_spell::SNAPSHOT_TYPE_ACTOR_VITALS_V1,
        payload: INITIAL_VITALS,
    });
    for frame in encode_single_chunk_snapshot(1, 1, 40, &snapshots)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn replay(mut peer: DuplexStream, observed: oneshot::Receiver<()>) -> TestResult {
    send_join(&mut peer).await?;
    for (command_id, (vitals, status)) in (1..=3).zip([
        (RISE, REST_ELIGIBLE),
        (MAXIMUM, REST_ELIGIBLE),
        (SPEND, REST_OUTSIDE),
    ]) {
        let command = read_frame(&mut peer).await?;
        let command = decode_wire_envelope(&command)?.client_command(1)?;
        assert_eq!(command.command_id, command_id);
        assert_eq!(
            command.command_type,
            rest_status::COMMAND_TYPE_REST_STATUS_QUERY
        );
        assert!(command.payload.is_empty());
        let sequence = 39 + 2 * command_id;
        write_frame(
            &mut peer,
            &encode_state_delta(
                1,
                sequence,
                actor_spell::STATE_DOMAIN_ACTOR_VITALS,
                command_id,
                command_id + 1,
                actor_spell::DELTA_TYPE_ACTOR_VITALS_V1,
                vitals,
            )?,
        )
        .await?;
        write_frame(
            &mut peer,
            &encode_command_result(1, sequence + 1, command_id, CommandStatus::Accepted, status)?,
        )
        .await?;
    }
    observed.await?;
    Ok(())
}

async fn ready(mut condition: impl FnMut() -> bool) -> TestResult {
    tokio::time::timeout(DEADLINE, async {
        while !condition() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

#[test]
fn soul_rise_cap_and_spend_wire_replay_updates_the_hud_and_rest_panel() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> TestResult {
            ClientRuntime::new()?.block_on(async {
                let (client, peer) = tokio::io::duplex(64 * 1024);
                let (observed, finished) = oneshot::channel();
                let peer = tokio::spawn(replay(peer, finished));
                let session = Session::admit(
                    client,
                    Admission {
                        appearance_items: None,
                        schema_revision: 1,
                        character_id: CharacterId::decode(&id(4))?,
                        admission_material: b"c10-replay",
                        client_build_id: "c10-replay",
                        supported_capabilities: SUPPORTED,
                        deadline: DEADLINE,
                    },
                )
                .await?;
                let (link, commands, outbox) = play_channel();
                let playing = tokio::spawn(run_session(session, commands, outbox));
                ready(|| link.rest_status_panel().selected && link.actor_vitals().is_some())
                    .await?;
                assert_eq!(link.actor_vitals().ok_or("initial vitals")?.soul, 98);
                for (soul, mana, eligible) in [(99, 55, true), (100, 55, true), (97, 35, false)] {
                    link.rest_status_request();
                    ready(|| {
                        let panel = link.rest_status_panel();
                        !panel.pending
                            && panel.snapshot.is_some()
                            && link
                                .actor_vitals()
                                .is_some_and(|vitals| vitals.soul == soul)
                    })
                    .await?;
                    let vitals = link.actor_vitals().ok_or("projected vitals")?;
                    let panel = link.rest_status_panel();
                    let rest = panel.snapshot.ok_or("projected rest status")?;
                    assert_eq!((vitals.soul, vitals.mana), (soul, mana));
                    assert_eq!((rest.inside_resting_area, rest.soul), (eligible, eligible));
                    assert!(vitals_text(Some(&vitals)).contains(&format!("Soul: {soul}   ")));
                    let label = if eligible { "active" } else { "inactive" };
                    assert!(
                        panel_text(&panel)
                            .lines()
                            .any(|line| line == format!("Soul regeneration: {label}"))
                    );
                }
                observed
                    .send(())
                    .map_err(|_| "recording stopped before final reply")?;
                peer.await??;
                drop(link);
                tokio::time::timeout(DEADLINE, playing).await??;
                Ok(())
            })?
        })?
        .join()
        .map_err(|_| "C10 client replay thread panicked")?
}
