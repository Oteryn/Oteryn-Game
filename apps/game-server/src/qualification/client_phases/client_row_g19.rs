//! Capture a native Battle List metadata exchange over a live qualification session.

use super::*;
use oteryn_dev_client::{WireCapture, native_session::EntityKind};
use oteryn_protocol_oteryn::{CommandStatus, battle_metadata as wire};
use sha2::{Digest, Sha256};
use std::io::Write;

pub(super) async fn run(clients: &SeamClients<'_>) {
    let result =
        verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(capture(clients)))
            .await;
    match result {
        Ok(Ok(())) => evidence("e2e_capture scenario=G19.client status=CAPTURED"),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=G19.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=G19.client status=FAIL evidence=timeout"),
    }
}

async fn capture(clients: &SeamClients<'_>) -> TestResult {
    let root = std::path::PathBuf::from(
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("G19 requires a fresh capture directory")?,
    );
    let recorder = WireCapture::default();
    let mut a = connect_character_recording(clients, 0x82, 0, Some(recorder.clone())).await?;
    let mut b = connect_character(clients, 0x83, 1).await?;
    let peer = full_row_g19::own(&b)?;
    let family = full_row_g19::provisioned_family()?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    loop {
        let floor = a.world_spatial().actor_position.floor;
        let players = a
            .world_entities()
            .ok_or("G19 world entities absent")?
            .others()
            .filter(|entity| entity.kind == EntityKind::Player && entity.position.floor == floor)
            .map(|entity| entity.entity)
            .collect::<Vec<_>>();
        if players == [peer] {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("G19 expected only peer {peer:?}, observed {players:?}").into());
        }
        a.session_mut()
            .service_next_frame(Duration::from_secs(2))
            .await?;
        full_row_g19::check_events(&mut a)?;
    }
    let sequence = a.last_server_sequence();
    let payload = wire::encode_query(&[peer]).ok_or("G19 metadata query encode failed")?;
    let reply = a
        .session_mut()
        .gated_command(17, wire::COMMAND_TYPE_BATTLE_METADATA_QUERY, &payload)
        .await?;
    let expected = wire::PlayerMetadata {
        entity: peer,
        vocation: Some(family),
        same_guild: Some(false),
    };
    if reply.status != CommandStatus::Accepted
        || wire::decode_reply(&reply.payload).as_deref() != Some(&[expected])
    {
        return Err(format!("G19 metadata expected {expected:?}, received {reply:?}").into());
    }
    let session = *a.join_snapshot().game_session_id.as_bytes();
    harness_support::asserted_logout(&mut a, clients.url).await?;
    harness_support::asserted_logout(&mut b, clients.url).await?;
    full_row_g19::check_events(&mut a)?;
    full_row_g19::check_events(&mut b)?;
    drop(a);
    let (incoming, outgoing) = recorder.finish().await?;
    let manifest = serde_json::to_vec(&serde_json::json!({
        "character": clients.characters[0],
        "session": session,
        "peer": peer.identity,
        "generation": peer.generation,
        "sequence": sequence,
        "reply_sequence": reply.server_sequence,
        "command_id": reply.command_id,
        "family": family,
    }))?;
    let mut hashes = Vec::new();
    for (name, bytes) in [
        ("g19-server.bin", incoming),
        ("g19-client.bin", outgoing),
        ("g19-meta.json", manifest),
    ] {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(root.join(name))?
            .write_all(&bytes)?;
        let digest: String = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        hashes.push(format!("{name}={digest}"));
    }
    evidence(&format!("G19 wire capture {}", hashes.join(" ")));
    Ok(())
}
