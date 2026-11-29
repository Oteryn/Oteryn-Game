//! The two TLS sessions' original server frames. Client bootstrap credentials are never recorded.
use super::*;
#[cfg(test)]
use oteryn_dev_client::native_session::Admission;
use std::{pin::Pin, sync::Mutex, task::Context};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

pub(super) const CAPABILITIES: &[u32] = &[
    oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
    oteryn_protocol_oteryn::world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
    oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
    oteryn_protocol_oteryn::attack::CAPABILITY_ATTACK_V1,
    oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
    oteryn_protocol_oteryn::logout::CAPABILITY_LOGOUT_V1,
    oteryn_protocol_oteryn::capability_tables::CAPABILITY_WORLD_SPATIAL_FIELDS,
    charm::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1,
    oteryn_protocol_oteryn::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
];

const INITIAL: &str = "w06-initial.bin";
const RELOG: &str = "w06-relog.bin";
const BOUNDARIES: &str = "w06-boundaries.json";
const HEAD: &str = "w06-head.txt";

pub(super) type ObservedWire = Arc<Mutex<Vec<u8>>>;

pub(super) struct Recorder {
    tls: tokio_rustls::client::TlsStream<TcpStream>,
    wire: ObservedWire,
}

impl Recorder {
    pub(super) fn new(tls: tokio_rustls::client::TlsStream<TcpStream>, wire: ObservedWire) -> Self {
        Self { tls, wire }
    }
}

impl AsyncRead for Recorder {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        let result = Pin::new(&mut this.tls).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = result {
            let mut wire = this
                .wire
                .lock()
                .map_err(|_| io::Error::other("W06 capture lock"))?;
            let bytes = &buf.filled()[before..];
            if wire.len() + bytes.len() > 16 * 1024 * 1024 {
                return Poll::Ready(Err(io::Error::other("W06 capture limit exceeded")));
            }
            wire.extend_from_slice(bytes);
        }
        result
    }
}

impl AsyncWrite for Recorder {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().tls).poll_write(cx, bytes)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().tls).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().tls).poll_shutdown(cx)
    }
}

pub(super) fn len(wire: &ObservedWire) -> TestResult<usize> {
    Ok(wire.lock().map_err(|_| "W06 capture lock")?.len())
}

pub(super) fn tail(wire: &ObservedWire, start: usize) -> TestResult<Vec<u8>> {
    Ok(wire
        .lock()
        .map_err(|_| "W06 capture lock")?
        .get(start..)
        .ok_or("W06 capture offset")?
        .to_vec())
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Boundaries {
    character: [u8; 16],
    reward_command: u64,
    initial_logout: (usize, u64),
    relog_logout: (usize, u64),
}

pub(super) fn save(
    directory: &Path,
    head: &str,
    character: [u8; 16],
    initial: (&ObservedWire, u64, (usize, u64)),
    relog: &ObservedWire,
    relog_logout: (usize, u64),
) -> TestResult {
    use std::io::Write;
    let (initial, reward_command, initial_logout) = initial;
    let boundaries = serde_json::to_vec(&Boundaries {
        character,
        reward_command,
        initial_logout,
        relog_logout,
    })?;
    for (name, contents) in [
        (INITIAL, tail(initial, 0)?),
        (RELOG, tail(relog, 0)?),
        (BOUNDARIES, boundaries),
        (HEAD, head.as_bytes().to_vec()),
    ] {
        std::fs::File::create_new(directory.join(name))?.write_all(&contents)?;
    }
    Ok(())
}

#[cfg(test)]
async fn verify_raid_frames(
    mut input: &[u8],
    mut map: oteryn_protocol_oteryn::world_map::MapViewBinding,
    fields: oteryn_protocol_oteryn::world_spatial_entities::EntityFields,
    portal: MapDefinition,
    race: u16,
    reward_command: u64,
) -> TestResult {
    use oteryn_protocol_oteryn::{
        decode_command_result, decode_state_delta, world_map, world_spatial,
        world_spatial_entities::decode_world_spatial_entities_delta_with_sidecar,
    };

    let mut portal_at = None;
    let mut consumed = false;
    let mut raid = Vec::new();
    let mut reward_replies = [false; 2];
    while !input.is_empty() {
        let frame = oteryn_dev_client::native_session::read_frame(&mut input).await?;
        let envelope = decode_wire_envelope(&frame)?;
        envelope.validate(oteryn_protocol_oteryn::Direction::ServerToClient, true)?;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(envelope.payload())?;
            let Some(index @ 0..=1) = reply.command_id.checked_sub(reward_command) else {
                continue;
            };
            assert_eq!(reply.status, CommandStatus::Accepted);
            assert!(consumed && !raid.is_empty() && raid.iter().all(|(_, left)| *left));
            if index == 0 {
                assert_completion_card(reply.payload, race, true)?;
            } else {
                assert_charm_balance(reply.payload, POINTS)?;
            }
            assert!(!std::mem::replace(
                &mut reward_replies[usize::try_from(index)?],
                true
            ));
        }
        if envelope.message_type() != MessageType::StateDelta {
            continue;
        }
        let delta = decode_state_delta(envelope.payload())?;
        match delta.domain_id {
            world_map::STATE_DOMAIN_WORLD_MAP_VIEW => {
                let update = world_map::decode_world_map_delta(&map, delta.payload)
                    .map_err(|error| format!("W06 replay map: {error:?}"))?;
                map = update.header;
                for tile in &update.tiles {
                    let present = tile.items.iter().any(|item| item.definition == portal);
                    if present {
                        assert!(!consumed, "W06 replay opened a second portal");
                        if let Some(at) = portal_at {
                            assert_eq!(tile.position, at);
                        } else {
                            portal_at = Some(tile.position);
                        }
                    } else if portal_at == Some(tile.position) {
                        consumed = true;
                    }
                }
            }
            world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY if portal_at.is_some() => {
                let (update, _, _) =
                    decode_world_spatial_entities_delta_with_sidecar(delta.payload, fields)
                        .map_err(|error| format!("W06 replay visibility: {error:?}"))?;
                for entry in update.enter.iter().filter(|entry| is_rat(entry)) {
                    assert!(
                        !raid.iter().any(|(id, _)| *id == entry.entity),
                        "W06 duplicate raid entry"
                    );
                    raid.push((entry.entity, false));
                }
                for target in update.leave {
                    if let Some((_, left)) = raid.iter_mut().find(|(id, _)| *id == target) {
                        assert!(!*left, "W06 duplicate raid removal");
                        *left = true;
                    }
                }
            }
            _ => {}
        }
    }
    assert!(
        portal_at.is_some() && consumed,
        "W06 replay portal appearance and consumption"
    );
    assert_eq!(reward_replies, [true, true], "W06 replay post-raid reward");
    let count = usize::from(EchoRaidPlan::new(WARDEN_ADDS_MIN)?.spawn_count());
    assert_eq!(raid.len(), count, "W06 replay raid size");
    assert!(
        raid.iter().all(|(_, dead)| *dead),
        "W06 replay raid has surviving actors"
    );
    Ok(())
}

#[cfg(test)]
async fn replay_join(
    wire: &[u8],
    character: [u8; 16],
) -> TestResult<Session<tokio::io::Join<&[u8], tokio::io::Sink>>> {
    // Bootstrap is written to a sink. Every byte consumed by the native client comes
    // from the selected live session, including ServerAccepted and the complete snapshot.
    Ok(Session::admit(
        tokio::io::join(wire, tokio::io::sink()),
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&character)?,
            admission_material: b"offline replay transport",
            client_build_id: "oteryn-dev-client/w06-replay",
            supported_capabilities: CAPABILITIES,
            deadline: Duration::from_secs(5),
        },
    )
    .await?)
}

#[cfg(test)]
#[tokio::test]
async fn w06_live_raid_and_fresh_admission_replay() -> TestResult {
    let Some(directory) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        // Ordinary unit runs have no server to record. The gate requires fresh files before
        // invoking this test and supplies the exact candidate head.
        return Ok(());
    };
    let directory = Path::new(&directory);
    let head = required("OTERYN_E2E_CAPTURE_HEAD")?;
    assert_eq!(std::fs::read_to_string(directory.join(HEAD))?, head);
    let initial = std::fs::read(directory.join(INITIAL))?;
    let relog = std::fs::read(directory.join(RELOG))?;
    let Boundaries {
        character,
        reward_command,
        initial_logout: before_logout,
        relog_logout: after_logout,
    } = serde_json::from_slice(&std::fs::read(directory.join(BOUNDARIES))?)?;
    let mut before = replay_join(&initial, character).await?;
    let race = rat_race()?;
    let binding = before
        .world_map_snapshot()
        .ok_or("W06 replay map missing")?
        .header;
    check_reward(&mut before, race, false, 0).await?;
    let fields = oteryn_protocol_oteryn::world_spatial_entities::EntityFields::selected(
        before.selected_capabilities(),
    );
    // Snapshot transfer and the first query are already validated by the native Session.
    // Scan complete post-admission frames through the last pre-logout publication.
    let mut packets = initial
        .get(..before_logout.0)
        .ok_or("W06 replay hunt boundary")?;
    loop {
        let frame = oteryn_dev_client::native_session::read_frame(&mut packets).await?;
        if decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit {
            break;
        }
    }
    let index = provisioning::item_index()?;
    let portal = MapDefinition::Item(provisioning::item_reference(
        &index,
        u32::from(PORTAL_ITEM_ID),
    )?);
    verify_raid_frames(packets, binding, fields, portal, race, reward_command).await?;
    let mut after = replay_join(&relog, character).await?;
    assert_ne!(
        before.join_snapshot().game_session_id,
        after.join_snapshot().game_session_id
    );
    assert_eq!(after.next_command_id(), 1);
    check_reward(&mut after, race, true, POINTS).await?;
    for (offset, command, bytes) in [
        (before_logout.0, before_logout.1, &initial),
        (after_logout.0, after_logout.1, &relog),
    ] {
        let mut tail = bytes.get(offset..).ok_or("W06 replay logout boundary")?;
        drain_through_logout(&mut tail, command, &[]).await?;
        assert!(
            tail.is_empty(),
            "W06 unexpected bytes after accepted logout"
        );
    }
    println!("W06_REPLAY_EXECUTED head={head}");
    Ok(())
}
