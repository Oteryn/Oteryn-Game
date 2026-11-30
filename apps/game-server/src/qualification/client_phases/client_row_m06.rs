//! M06's real key acquisition and byte-for-byte node replay.

use super::*;
use oteryn_dev_client::native_session::{Admission, GatedCommandResult, Session, SessionStream};
use oteryn_protocol_oteryn::refusal_detail::{CAPABILITY_REFUSAL_DETAIL_V1, split_refusal_detail};
use oteryn_protocol_oteryn::world_map::{MapOrigin, WorldMapViewSnapshot};
use oteryn_protocol_oteryn::world_object::{
    CAPABILITY_RUNE_USE_V1, CAPABILITY_WORLD_INTERACTION_V1, UseDisposition, WorldObjectTarget,
    decode_use_result_with_gate, encode_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use std::io;
use std::pin::Pin;
use std::sync::{Mutex, MutexGuard};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

const ACTOR: usize = 1;

pub(super) const fn at(x: u16, y: u16, floor: i8) -> TilePos {
    TilePos { x, y, floor }
}

pub(super) fn world_for(clients: &SeamClients<'_>) -> TestResult<&'static BundleWorld> {
    load_world(
        std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?,
        &serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )
}

pub(super) fn target(
    world: &BundleWorld,
    at: TilePos,
    ordinal: u8,
    revision: u64,
) -> TestResult<WorldObjectTarget> {
    let key = crate::map::view::placement_key(at, ordinal).ok_or("M06 placement key")?;
    Ok(WorldObjectTarget {
        placement: [world.base().digest().as_slice(), &key.to_be_bytes()].concat(),
        expected_revision: revision,
    })
}

pub(super) fn wire_position(at: TilePos) -> ActorPosition {
    ActorPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    }
}

fn pose(map: &WorldMapViewSnapshot, at: TilePos, ordinal: u8) -> TestResult<(u16, u64)> {
    map.tiles
        .iter()
        .find(|tile| tile.position == wire_position(at))
        .and_then(|tile| {
            tile.items.iter().find_map(|item| match item.origin {
                MapOrigin::BaseOrdinal { ordinal: index, object_revision } if index == ordinal => {
                    Some((item.appearance_id, object_revision))
                }
                _ => None,
            })
        })
        .ok_or_else(|| format!("M06 missing authored map placement {at:?}/{ordinal}").into())
}

pub(super) fn assert_pose(
    session: &Session<impl SessionStream>,
    world: &BundleWorld,
    at: TilePos,
    expected: (u16, u64),
) -> TestResult {
    let map = session.world_map_snapshot().ok_or("M06 missing map")?;
    assert_eq!(map.header.bundle_digest, world.base().digest());
    assert_eq!(pose(&map, at, 1)?, expected);
    Ok(())
}

pub(super) async fn wait_for_pose(
    session: &mut Session<impl SessionStream>,
    world: &BundleWorld,
    at: TilePos,
    before: (u16, u64),
    after: (u16, u64),
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    loop {
        let map = session.world_map_snapshot().ok_or("M06 missing map")?;
        if pose(&map, at, 1)? != before {
            return assert_pose(session, world, at, after);
        }
        session.wait_for_events(deadline.saturating_duration_since(tokio::time::Instant::now())).await?;
    }
}

pub(super) async fn use_map(
    session: &mut Session<impl SessionStream>,
    target: &WorldObjectTarget,
    expected: UseDisposition,
) -> TestResult {
    let payload = encode_use_intent(target).map_err(|error| format!("M06 map USE: {error:?}"))?;
    let reply = session.world_context_use(&payload).await?;
    require_use_result(&reply, expected, session.selected_capabilities())
}

pub(super) fn require_use_result(
    reply: &GatedCommandResult,
    expected: UseDisposition,
    selected: &[u32],
) -> TestResult {
    let observed = if reply.status == CommandStatus::Rejected
        && reply.payload == oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL
    {
        "refusal=Busy".to_owned()
    } else {
        let decoded = split_refusal_detail(&reply.payload)
            .map_err(|error| format!("refusal_detail_error={error:?}"))
            .and_then(|(body, refusal)| {
                decode_use_result_with_gate(body)
                    .map(|(disposition, gate)| (disposition, gate, refusal))
                    .map_err(|error| format!("use_result_error={error:?} refusal={refusal:?}"))
            });
        match decoded {
            Ok((disposition, gate, refusal)) => {
                let negotiated = (refusal.is_none() || selected.contains(&CAPABILITY_REFUSAL_DETAIL_V1))
                    && (!(disposition.needs_world_interaction() || gate.is_some())
                        || selected.contains(&CAPABILITY_WORLD_INTERACTION_V1))
                    && (!disposition.needs_rune_use() || selected.contains(&CAPABILITY_RUNE_USE_V1));
                if reply.status == CommandStatus::Accepted
                    && disposition == expected
                    && disposition != UseDisposition::Rejected
                    && (disposition != UseDisposition::Committed || refusal.is_none())
                    && negotiated
                {
                    return Ok(());
                }
                format!("disposition={disposition:?} refusal={refusal:?} gate_message={gate:?} negotiated={negotiated}")
            }
            Err(error) => error,
        }
    };
    Err(format!(
        "M06 USE expected {expected:?} command_id={} server_sequence={} status={:?} {observed} payload={:x?}",
        reply.command_id, reply.server_sequence, reply.status, reply.payload,
    ).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m06_use_reports_the_typed_node_refusal() {
        let reply = GatedCommandResult {
            command_id: 4,
            status: CommandStatus::Rejected,
            server_sequence: 6,
            payload: vec![8, 6, 0x78, 1],
        };
        let result = require_use_result(
            &reply,
            UseDisposition::Committed,
            &[CAPABILITY_REFUSAL_DETAIL_V1],
        );
        assert!(result.is_err_and(|error| error.to_string().contains("NotPossible")));
    }

    #[test]
    fn m06_use_recognizes_only_the_negotiated_expected_result() -> TestResult {
        let reply = GatedCommandResult {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 2,
            payload: vec![8, 11, 0x78, 8],
        };
        let selected = [CAPABILITY_WORLD_INTERACTION_V1, CAPABILITY_REFUSAL_DETAIL_V1];
        require_use_result(&reply, UseDisposition::Locked, &selected)?;
        assert!(require_use_result(&reply, UseDisposition::Locked, &selected[..1]).is_err());
        assert!(require_use_result(&reply, UseDisposition::Locked, &selected[1..]).is_err());
        assert!(require_use_result(&reply, UseDisposition::Committed, &selected).is_err());
        let committed_with_detail = GatedCommandResult {
            payload: vec![8, 1, 0x78, 1],
            ..reply
        };
        assert!(require_use_result(&committed_with_detail, UseDisposition::Committed, &selected).is_err());
        Ok(())
    }
}

pub(super) async fn place(clients: &SeamClients<'_>, index: usize, at: TilePos) -> TestResult {
    wait_character_released(clients, index).await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let position = wire_position(at);
    let updated = sqlx::query(
        "UPDATE game_character_last_positions
         SET tile_x=$1, tile_y=$2, tile_floor=$3, write_sequence=write_sequence+1
         WHERE character_id=encode($4,'hex')::uuid AND world_id=encode($5,'hex')::uuid",
    )
    .bind(position.x)
    .bind(position.y)
    .bind(position.floor)
    .bind(clients.characters[index].as_slice())
    .bind(clients.world.as_slice())
    .execute(&mut db)
    .await?;
    assert_eq!(updated.rows_affected(), 1);
    evidence(&format!("FIXTURE row=M06 name=placement character={index} tile={at:?}"));
    Ok(())
}

pub(super) async fn track(
    clients: &SeamClients<'_>,
    index: usize,
    key: &str,
) -> TestResult<Option<i64>> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "SELECT t.value FROM game_character_quest_tracks t JOIN game_character_roots r USING(character_id)
         WHERE r.character_id=encode($1,'hex')::uuid AND r.world_id=encode($2,'hex')::uuid
           AND t.track_key=$3",
    )
    .bind(clients.characters[index].as_slice())
    .bind(clients.world.as_slice())
    .bind(key)
    .fetch_optional(&mut db)
    .await?)
}

#[derive(Default, Clone)]
pub(super) struct Trace(Arc<Mutex<Vec<u8>>>);

impl Trace {
    fn lock(&self) -> io::Result<MutexGuard<'_, Vec<u8>>> {
        self.0.lock().map_err(|_| io::Error::other("M06 trace lock poisoned"))
    }
}

struct Recorded<S> {
    stream: S,
    trace: Trace,
}

impl<S: AsyncRead + Unpin> AsyncRead for Recorded<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let start = buf.filled().len();
        let result = Pin::new(&mut self.stream).poll_read(cx, buf);
        if matches!(result, Poll::Ready(Ok(()))) {
            self.trace.lock()?.extend_from_slice(&buf.filled()[start..]);
        }
        result
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Recorded<S> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

pub(super) async fn connect(
    clients: &SeamClients<'_>,
    tag: u8,
    index: usize,
) -> TestResult<(Session<impl SessionStream>, Trace)> {
    wait_character_released(clients, index).await?;
    let generation = platform_generation(clients.descriptor, &clients.accounts[index]).await?;
    let (nonce, attempt) = fresh_grant_material(tag)?;
    let grant = sign_grant(
        &Grant {
            signing: clients.signing, key_id: clients.key_id,
            account_id: &clients.accounts[index], character_id: clients.characters[index],
            world_id: clients.world, channel_id: clients.channel,
            security_generation: generation, scope_generation: clients.scope_generation,
            nonce, attempt,
        },
        now_seconds()?,
    );
    let deadline = Duration::from_secs(20);
    let connector = connector(clients.certificate, &EXACT)?;
    let stream = tokio::time::timeout(deadline, async {
        let tcp = TcpStream::connect(clients.address).await?;
        Ok::<_, Box<dyn std::error::Error>>(connector.connect(ServerName::try_from("localhost")?, tcp).await?)
    }).await??;
    assert_eq!(stream.get_ref().1.alpn_protocol(), Some(oteryn_protocol_oteryn::ALPN_OTERYN_GAME_V1.as_bytes()));
    let trace = Trace::default();
    let session = Session::admit(
        Recorded { stream, trace: trace.clone() },
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&clients.characters[index])?,
            admission_material: grant.as_bytes(),
            client_build_id: "oteryn-dev-client/m06",
            supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
            deadline,
        },
    ).await?;
    verdict::Harness::global().progress("M06 admission");
    Ok((session, trace))
}

pub(super) async fn asserted_logout_with_trace(
    session: &mut Session<impl SessionStream>,
    trace: &Trace,
    url: &str,
) -> TestResult {
    let command = session.next_command_id();
    let start = trace.lock()?.len();
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(url).await?;
    harness_support::asserted_session_logout(session, &mut database).await?;
    // The expected tail has no late inventory, container, or quest publications.
    let frames = trace.lock()?[start..].to_vec();
    let mut tail = frames.as_slice();
    harness_support::drain_logout_frames(&mut tail, command, &[], None, None).await?;
    assert!(tail.is_empty(), "M06 has bytes beyond the logout reply");
    Ok(())
}

// WORLDINT0-RL-02 starts a 200 ms action window even when USE is refused.
// Observe a server probe across that window before sending the distinct USE-WITH.
pub(super) async fn await_action_window(
    session: &mut Session<impl SessionStream>,
    trace: &Trace,
) -> TestResult {
    let start = trace.lock()?.len();
    let ready = tokio::time::Instant::now() + Duration::from_millis(200);
    let deadline = ready + Duration::from_secs(12);
    loop {
        if tokio::time::Instant::now() >= deadline {
            return Err("M06 action window had no server liveness probe".into());
        }
        session.service_liveness(Duration::from_millis(250)).await?;
        let frames = trace.lock()?[start..].to_vec();
        let mut tail = frames.as_slice();
        while !tail.is_empty() {
            let frame = oteryn_dev_client::native_session::read_frame(&mut tail).await?;
            let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::LivenessProbe
                && tokio::time::Instant::now() >= ready
            {
                return Ok(());
            }
        }
    }
}

pub(super) fn write_capture(trace: &Trace, key: std::num::NonZeroU32) -> TestResult<String> {
    use sha2::{Digest as _, Sha256};
    let dir = required("E2E_ALL_CAPTURE_DIR")?;
    let run = required("NODE_BOOT_CAPTURE_RUN")?;
    let bytes = trace.lock()?.clone();
    std::fs::write(Path::new(&dir).join("m06-wire.bin"), &bytes)?;
    std::fs::write(Path::new(&dir).join("m06-run.txt"), &run)?;
    let hash: String = Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!("run={run} wire_sha256={hash} key_definition_ref={key}"))
}

pub(super) fn report_capture(result: TestResult<String>) {
    match result {
        Ok(binding) => evidence(&format!("e2e_capture scenario=M06.client status=CAPTURED {binding}")),
        Err(error) => evidence(&format!("e2e_all scenario=M06.client status=FAIL cause=server-failed root=M06.client/capture evidence={error}")),
    }
}

async fn capture(clients: &SeamClients<'_>) -> TestResult<String> {
    let world = world_for(clients)?;
    let (trace, key) = super::full_row_m06::key_journey(clients, world, ACTOR).await?;
    write_capture(&trace, key)
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    report_capture(verdict::observe(capture(clients)).await);
}
