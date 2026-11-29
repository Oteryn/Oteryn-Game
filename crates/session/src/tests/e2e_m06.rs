//! Replay the original node frames through Session admission, key USE-WITH, and logout.

use super::*;
use oteryn_protocol_oteryn::world_map::{MapOrigin, WorldMapViewSnapshot};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
    decode_use_result, encode_item_use_intent,
};
use std::num::NonZeroU32;
use std::path::Path;
use std::process::Command;

const LOCK: ActorPosition = ActorPosition {
    x: 32190,
    y: 32432,
    floor: 8,
};
const APPROACH: ActorPosition = ActorPosition { y: 32431, ..LOCK };
// Crystal 201189f8 Fibula startup selector, and the server's 1631/1632/1633 door family.
const PLACEMENT_KEY: u64 = 138_257_122_723_841;
const CLOSED: (u16, u64) = (1631, 0);
const OPEN: (u16, u64) = (1633, 1);

#[test]
fn e2e_m06_replays_current_node_key_door() -> Result<(), BoxError> {
    let Some(path) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        // Ordinary Session unit tests run without a live node replay request.
        eprintln!("M06_REPLAY=NOT_REQUESTED");
        return Ok(());
    };
    let dir = Path::new(&path);
    let wire = dir.join("m06-wire.bin");
    let run = std::env::var("NODE_BOOT_CAPTURE_RUN")?;
    let head = command_text(Command::new("git").args(["rev-parse", "HEAD"]))?;
    if run
        .split_once(':')
        .is_none_or(|(sha, nonce)| sha != head.trim() || !nonce.starts_with("capture-start."))
        || std::fs::read_to_string(dir.join("m06-run.txt"))? != run
    {
        return Err("M06 capture belongs to a different commit or run".into());
    }
    let hash = command_text(Command::new("sha256sum").arg(&wire))?;
    let hash = hash
        .split_whitespace()
        .next()
        .ok_or("M06 missing wire hash")?;
    let log = std::fs::read_to_string(
        std::env::var_os("NODE_BOOT_CAPTURE_LOG").ok_or("missing node verdict log")?,
    )?;
    let source = format!(
        "SEAM_EVIDENCE e2e_capture scenario=M06.client status=CAPTURED run={run} wire_sha256={hash} key_definition_ref="
    );
    let mut matches = log.lines().filter_map(|line| line.strip_prefix(&source));
    let key = matches
        .next()
        .ok_or("M06 wire hash has no matching verdict from the live node run")?
        .parse::<NonZeroU32>()?;
    if matches.next().is_some() {
        return Err("M06 wire hash has duplicate verdicts from the live node run".into());
    }
    // Read the compiler pin independently of the capture and compare it to the admitted map.
    let pin = std::env::var_os("NODE_BOOT_CAPTURE_WORLD_PIN").ok_or("missing compiler pin")?;
    let digest = command_text(
        Command::new("python3")
            .args([
                "-c",
                "import json, sys; print(json.load(open(sys.argv[1]))['digest'])",
            ])
            .arg(pin),
    )?;
    let digest = decode_digest(digest.trim())?;
    let bytes = std::fs::read(wire)?;
    let result = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || block_on(replay(&bytes, digest, key)).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "M06 replay thread panicked")?;
    result??;
    eprintln!("M06_REPLAY=EXECUTED run={run}");
    Ok(())
}

fn command_text(command: &mut Command) -> Result<String, BoxError> {
    let result = command.output()?;
    if !result.status.success() {
        return Err(format!("M06 provenance command failed with {}", result.status).into());
    }
    Ok(String::from_utf8(result.stdout)?)
}

fn decode_digest(hex: &str) -> Result<[u8; 32], BoxError> {
    if hex.len() != 64 || !hex.is_ascii() {
        return Err("M06 expected a 32-byte compiler digest".into());
    }
    let mut digest = [0; 32];
    for (index, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16)?;
    }
    Ok(digest)
}

fn pose(map: &WorldMapViewSnapshot) -> Option<(u16, u64)> {
    map.tiles
        .iter()
        .find(|tile| tile.position == LOCK)?
        .items
        .iter()
        .find_map(|item| match item.origin {
            MapOrigin::BaseOrdinal {
                ordinal: 1,
                object_revision,
            } => Some((item.appearance_id, object_revision)),
            _ => None,
        })
}

async fn replay(bytes: &[u8], digest: [u8; 32], key: NonZeroU32) -> Result<(), BoxError> {
    let (client, peer) = tokio::io::duplex(256 * 1024);
    let bytes = bytes.to_vec();
    let server = tokio::spawn(async move { replay_peer(peer, &bytes).await });
    let result = replay_client(client, digest, key).await;
    let served = server.await?;
    result?;
    served
}

async fn replay_peer(mut peer: DuplexStream, bytes: &[u8]) -> Result<(), BoxError> {
    let mut replies = Vec::new();
    let mut remaining = bytes;
    let mut reply_end = 0;
    while !remaining.is_empty() {
        let offset = bytes.len() - remaining.len();
        let frame = read_frame(&mut remaining).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            replies.push((offset, envelope.connection_generation(), result.command_id));
            reply_end = bytes.len() - remaining.len();
        }
    }
    let [(first, _, _), _, _] = replies.as_slice() else {
        return Err("M06 expected three live command results".into());
    };
    assert_eq!(
        reply_end,
        bytes.len(),
        "unexpected frames beyond the captured logout"
    );

    let bootstrap = read_frame(&mut peer).await?;
    let envelope = decode_wire_envelope(&bootstrap)?;
    envelope.validate(Direction::ClientToServer, false)?;
    assert_eq!(envelope.message_type(), MessageType::ClientBootstrap);
    peer.write_all(&bytes[..*first]).await?;

    // The peer sends the exact framed bytes. A reply becomes available after
    // Session issues its command, so an idle reader cannot consume the next reply.
    let commands = [
        COMMAND_TYPE_USE_INTENT,
        COMMAND_TYPE_USE_INTENT,
        logout::COMMAND_TYPE_LOGOUT_INTENT,
    ];
    for (index, command_type) in commands.into_iter().enumerate() {
        let (offset, generation, id) = replies[index];
        loop {
            let frame = read_frame(&mut peer).await?;
            let envelope = decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::LivenessAck {
                envelope.validate(Direction::ClientToServer, true)?;
                continue;
            }
            let sent = envelope.client_command(generation)?;
            assert_eq!((sent.command_id, sent.command_type), (id, command_type));
            break;
        }
        let end = replies.get(index + 1).map_or(bytes.len(), |reply| reply.0);
        peer.write_all(&bytes[offset..end]).await?;
    }
    Ok(())
}

async fn replay_client(
    stream: DuplexStream,
    digest: [u8; 32],
    key: NonZeroU32,
) -> Result<(), BoxError> {
    let mut client = Session::admit(stream, admission_with(CLIENT_SUPPORTED_CAPABILITIES)?).await?;
    assert_eq!(client.world_spatial().actor_position, APPROACH);
    let start = client
        .world_map_snapshot()
        .ok_or("M06 replay missing admission map")?;
    assert_eq!(start.header.bundle_digest, digest);
    assert_eq!(pose(&start), Some(CLOSED));

    let placement = [digest.as_slice(), &PLACEMENT_KEY.to_be_bytes()].concat();
    let locked = client.use_object(&placement, 0).await?;
    assert_eq!(
        (locked.status, locked.disposition),
        (CommandStatus::Accepted, UseDisposition::Locked)
    );
    assert_eq!(client.world_spatial().actor_position, APPROACH);
    assert_eq!(
        pose(&client.world_map_snapshot().ok_or("M06 lost replay map")?),
        Some(CLOSED)
    );
    client.take_events();

    let inventory = client.inventory().ok_or("M06 replay missing inventory")?;
    let mut keys = inventory
        .entries
        .iter()
        .filter(|item| item.item_definition_ref == key);
    let key = keys.next().ok_or("M06 Fibula key absent from live join")?;
    assert!(keys.next().is_none());
    assert_eq!(key.count.get(), 1);
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(key.handle),
        use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
            placement,
            expected_revision: 0,
        })),
        use_with_position: None,
        use_with: None,
    })
    .map_err(|error| format!("{error:?}"))?;
    let opened = client.world_context_use(&payload).await?;
    assert_eq!(opened.status, CommandStatus::Accepted);
    assert_eq!(
        decode_use_result(&opened.payload).map_err(|error| format!("{error:?}"))?,
        UseDisposition::Committed
    );

    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let events = client
            .wait_for_events(deadline.saturating_duration_since(tokio::time::Instant::now()))
            .await?;
        if let Some(event) = events.iter().find_map(|event| match event {
            SessionEvent::WorldMap(event)
                if event.value.tiles.iter().any(|tile| tile.position == LOCK) =>
            {
                Some(event)
            }
            _ => None,
        }) {
            assert!(event.server_sequence > opened.server_sequence);
            assert_eq!(event.new_revision, event.base_revision + 1);
            let map = client
                .world_map_snapshot()
                .ok_or("M06 lost updated replay map")?;
            assert_eq!(map.header.bundle_digest, digest);
            assert_eq!(pose(&map), Some(OPEN));
            break;
        }
    }
    let result = client.logout().await?;
    assert_eq!(
        result.result,
        Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    );
    Ok(())
}
