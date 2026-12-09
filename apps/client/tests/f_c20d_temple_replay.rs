//! Replay server-emitted lethal and successor snapshot payloads through native play.
use oteryn_client::combat_input::PlayCommand;
use oteryn_client::input::StepDir;
use oteryn_client::play::{PlayView, play_channel};
use oteryn_protocol_oteryn::actor_spell::{decode_actor_vitals, decode_actor_vitals_delta};
use oteryn_protocol_oteryn::world_spatial::decode_world_spatial;
use oteryn_renderer::TileCoord;
use oteryn_session::{AppliedDelta, SessionEvent};
use tokio::sync::mpsc::error::TryRecvError;

// Copied byte-for-byte from C20D_SOCKET_CAPTURE in f_c20d_socket.rs.
// These are the lethal StateDelta payload and the successor's two SnapshotChunk domains.
const LETHAL: &[u8] = &[0x10, 0xb9, 0x01, 0x18, 0x5a, 0x20, 0x5a, 0x28, 0x64];
const TEMPLE_SPATIAL: &[u8] = &[
    0x0a, 0x20, 0x51, 0x22, 0xeb, 0xb7, 0x9f, 0x74, 0x45, 0xcd, 0xfc, 0xf0, 0xab, 0xc3, 0xd4, 0x3a,
    0xa2, 0x9b, 0xef, 0x08, 0xfb, 0xc0, 0x0b, 0x45, 0x46, 0x91, 0x6b, 0xd3, 0xa3, 0x93, 0x8d, 0xcf,
    0x32, 0xbf, 0x12, 0x04, 0x08, 0x14, 0x18, 0x0e,
];
const REFILL: &[u8] = &[
    0x08, 0x96, 0x01, 0x10, 0x96, 0x01, 0x18, 0x37, 0x20, 0x37, 0x28, 0x64, 0x38, 0x01,
];

fn observed<T>(value: T, revision: u64) -> AppliedDelta<T> {
    AppliedDelta {
        server_sequence: revision,
        base_revision: revision - 1,
        new_revision: revision,
        value,
    }
}

#[test]
fn captured_temple_refill_resets_native_input_before_the_next_step()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(9, 0), 7, &[])?;
    let lethal = decode_actor_vitals_delta(LETHAL, false).map_err(|error| format!("{error:?}"))?;
    assert_eq!(lethal.health, 0);

    // A local arrow is queued when the lethal frame arrives. A second attempt
    // through the mailbox while dead must also stay off the command stream.
    view.arrow(StepDir::North);
    outbox.push(vec![SessionEvent::ActorVitals(observed(lethal, 1))]);
    assert_eq!(view.tick(&link), Ok(()));
    assert!(view.gameplay_input_blocked(&link));
    assert_eq!(view.map_center(), (9, 0, 7));
    link.request(StepDir::East);
    assert_eq!(commands.try_recv(), Err(TryRecvError::Empty));

    let temple = decode_world_spatial(TEMPLE_SPATIAL).map_err(|error| format!("{error:?}"))?;
    let refill = decode_actor_vitals(REFILL).map_err(|error| format!("{error:?}"))?;
    outbox.push(vec![
        SessionEvent::WorldSpatial(observed(temple, 2)),
        SessionEvent::ActorVitals(observed(refill, 2)),
    ]);
    assert_eq!(view.tick(&link), Ok(()));
    assert_eq!(view.map_center(), (10, 0, 7));
    let vitals = link.actor_vitals().ok_or("native refill projection")?;
    assert_eq!(
        (
            vitals.health,
            vitals.max_health,
            vitals.mana,
            vitals.max_mana
        ),
        (150, 150, 55, 55)
    );
    assert!(view.acknowledge_death(&link));
    assert_eq!(view.tick(&link), Ok(()));
    assert_eq!(commands.try_recv(), Err(TryRecvError::Empty));

    view.arrow(StepDir::West);
    assert_eq!(view.tick(&link), Ok(()));
    assert_eq!(view.facing(), StepDir::West);
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::RegisteredExchange { .. }
    ));
    assert_eq!(commands.try_recv(), Err(TryRecvError::Empty));
    Ok(())
}
