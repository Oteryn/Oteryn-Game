use oteryn_client::play::{PlayLink, PlayView, play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{
    Admission, AppliedDelta, GatedSnapshot, Session, SessionEvent, read_frame, write_frame,
};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const TIMEOUT: Duration = Duration::from_secs(3);
const CAPS: &[u32] = &[83];
const DOMAIN: u32 = 48;
const WORLD: [u8; 16] = *b"world0\x70\x00\x80\x00world!";
const FIRST: [u8; 16] = *b"first0\x70\x00\x80\x00first!";
const SECOND: [u8; 16] = *b"second\x70\x00\x80\x00second";

// Domain 48 wire bytes for an open Channel and a premium-only Channel in the same World.
const JOIN: &[u8] =
    b"\x0a\x26\x0a\x10world0\x70\x00\x80\x00world!\x12\x10first0\x70\x00\x80\x00first!\x18\x00";
const SWITCH: &[u8] =
    b"\x0a\x26\x0a\x10world0\x70\x00\x80\x00world!\x12\x10second\x70\x00\x80\x00second\x18\x01";

// Crystal 201189f8 src/server/network/protocol/protocollogin.cpp:84-110 sends a
// named World and separate account premium information. Oteryn's in-play label
// uses World and Channel UUIDs and reports the served Channel's premium policy.
const JOIN_TEXT: &str = "World: 776f726c-6430-7000-8000-776f726c6421 | Channel: 66697273-7430-7000-8000-666972737421 | Premium-only: false";
const SWITCH_TEXT: &str = "World: 776f726c-6430-7000-8000-776f726c6421 | Channel: 7365636f-6e64-7000-8000-7365636f6e64 | Premium-only: true";

fn on_connection_stack(
    case: impl AsyncFnOnce() -> Result<(), Error> + Send + 'static,
) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(case())
        })?
        .join()
        .map_err(|_| "Channel HUD test thread failed")?
}

fn snapshot(
    generation: u64,
    sequence: u64,
    revision: u64,
    payload: &[u8],
) -> Result<[Vec<u8>; 3], Error> {
    let spatial =
        wire::world_spatial::encode_world_spatial(&wire::world_spatial::WorldSpatialObservation {
            content_generation: [1; 32],
            actor_position: wire::world_spatial::ActorPosition {
                x: 100,
                y: 200,
                floor: 0,
            },
        });
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let initial = [
        wire::DomainSnapshot {
            domain_id: 1,
            revision: 1,
            snapshot_type: 1,
            payload: &spatial,
        },
        wire::DomainSnapshot {
            domain_id: 2,
            revision: 1,
            snapshot_type: 1,
            payload: &overlay,
        },
        wire::DomainSnapshot {
            domain_id: DOMAIN,
            revision,
            snapshot_type: 1,
            payload,
        },
    ];
    let domains = if sequence == 1 {
        &initial[..]
    } else {
        &initial[2..]
    };
    Ok(wire::encode_single_chunk_snapshot(
        generation, sequence, sequence, domains,
    )?)
}

async fn send_frames(peer: &mut DuplexStream, frames: &[Vec<u8>]) -> Result<(), Error> {
    for frame in frames {
        write_frame(peer, frame).await?;
    }
    Ok(())
}

async fn admit(
    peer: &mut DuplexStream,
    generation: u64,
    channel: [u8; 16],
    payload: &[u8],
) -> Result<(), Error> {
    let hello = read_frame(peer).await?;
    assert_eq!(
        wire::decode_wire_envelope(&hello)?.message_type(),
        wire::MessageType::ClientBootstrap
    );
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&FIRST)?,
            world_id: wire::WorldId::decode(&WORLD)?,
            channel_id: wire::ChannelId::decode(&channel)?,
            connection_generation: generation,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPS,
        })?,
    )
    .await?;
    send_frames(peer, &snapshot(generation, 1, 1, payload)?).await
}

async fn wait_for_hud(
    view: &mut PlayView,
    link: &PlayLink,
    channel: [u8; 16],
) -> Result<(), Error> {
    tokio::time::timeout(TIMEOUT, async {
        loop {
            view.tick(link).map_err(|error| format!("{error:?}"))?;
            if link.social_channels().0 == Some(channel) {
                return Ok::<_, String>(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await??;
    Ok(())
}

async fn connect(
    generation: u64,
    channel: [u8; 16],
    payload: &[u8],
) -> Result<(Session<DuplexStream>, DuplexStream), Error> {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (joined, session) = tokio::join!(
        admit(&mut peer, generation, channel, payload),
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&SECOND)?,
                admission_material: b"channel-hud",
                client_build_id: "channel-hud",
                supported_capabilities: CAPS,
                deadline: TIMEOUT,
            }
        )
    );
    joined?;
    Ok((session?, peer))
}

#[test]
fn join_and_channel_replacement_keep_world_and_update_hud_and_party() -> Result<(), Error> {
    on_connection_stack(async || {
        let (session, mut peer) = connect(1, FIRST, JOIN).await?;
        let mut view = PlayView::from_join(session.join_snapshot())?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session, commands, outbox));

        wait_for_hud(&mut view, &link, FIRST).await?;
        assert_eq!(view.served_channel_text().as_deref(), Some(JOIN_TEXT));
        assert!(view.hud_status().contains(JOIN_TEXT));
        send_frames(&mut peer, &snapshot(1, 2, 2, SWITCH)?).await?;
        wait_for_hud(&mut view, &link, SECOND).await?;
        assert_eq!(view.served_channel_text().as_deref(), Some(SWITCH_TEXT));
        assert!(view.hud_status().contains(SWITCH_TEXT));
        assert!(!view.hud_status().contains(JOIN_TEXT));

        drop(link);
        tokio::time::timeout(TIMEOUT, task).await??;
        Ok(())
    })
}

fn replacement(revision: u64, payload: &[u8]) -> SessionEvent {
    SessionEvent::GatedSnapshotReplaced(AppliedDelta {
        server_sequence: revision,
        base_revision: revision - 1,
        new_revision: revision,
        value: GatedSnapshot {
            domain_id: DOMAIN,
            snapshot_type: 1,
            revision,
            payload: payload.to_vec(),
        },
    })
}

#[test]
fn malformed_channel_replacement_clears_hud_and_uses_admitted_party_channel() -> Result<(), Error> {
    let (link, _commands, outbox) = play_channel();
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 200), 7, &[])?;
    link.world_channels("", "7365636f-6e64-7000-8000-7365636f6e64", &[]);
    outbox.push(vec![replacement(1, JOIN)]);
    view.tick(&link).map_err(|error| format!("{error:?}"))?;
    assert!(view.hud_status().contains(JOIN_TEXT));
    assert_eq!(link.social_channels().0, Some(FIRST));

    // A truncated premium field cannot be presented as either premium policy.
    outbox.push(vec![replacement(2, &SWITCH[..SWITCH.len() - 1])]);
    view.tick(&link).map_err(|error| format!("{error:?}"))?;
    assert_eq!(view.served_channel_text(), None);
    assert!(!view.hud_status().contains("Premium-only:"));
    assert_eq!(link.social_channels().0, Some(SECOND));
    Ok(())
}

#[test]
fn reconnect_to_switched_channel_rejects_delayed_old_generation_snapshot() -> Result<(), Error> {
    on_connection_stack(async || {
        let (previous, previous_peer) = connect(1, FIRST, JOIN).await?;
        let mut view = PlayView::from_join(previous.join_snapshot())?;
        let (old_link, commands, outbox) = play_channel();
        let previous_task = tokio::spawn(run_session(previous, commands, outbox));
        wait_for_hud(&mut view, &old_link, FIRST).await?;
        assert_eq!(view.served_channel_text().as_deref(), Some(JOIN_TEXT));
        drop(old_link);
        tokio::time::timeout(TIMEOUT, previous_task).await??;
        drop(previous_peer);

        let (session, mut peer) = connect(2, SECOND, SWITCH).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session, commands, outbox));
        wait_for_hud(&mut view, &link, SECOND).await?;
        assert_eq!(view.served_channel_text().as_deref(), Some(SWITCH_TEXT));

        // Isolate the delayed begin from the independent chunk/commit generation checks.
        // It announces the old Channel at the exact next sequence and revision.
        let [old_begin, _, _] = snapshot(1, 2, 2, JOIN)?;
        let [_, chunk, commit] = snapshot(2, 2, 2, JOIN)?;
        send_frames(&mut peer, &[old_begin, chunk, commit]).await?;
        tokio::time::timeout(TIMEOUT, task).await??;
        assert!(
            view.tick(&link).is_err(),
            "the stale generation must end this stream"
        );
        assert_eq!(view.served_channel_text().as_deref(), Some(SWITCH_TEXT));
        assert_eq!(link.social_channels().0, Some(SECOND));
        Ok(())
    })
}
