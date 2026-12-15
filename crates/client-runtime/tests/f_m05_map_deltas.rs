//! Replay the bundle map payloads captured by the dispatch M05 ordinary-door case.
#[path = "support/world_item_actions.rs"]
#[allow(
    dead_code,
    reason = "this suite uses the shared Foundation framing and thread fixture"
)]
mod support;

use oteryn_client_runtime::world_interaction::{self, Action, Command, Selection, Target};
use oteryn_session::{
    ActorPosition, Admission, CharacterId, Session, read_frame, world_map, write_frame,
};
use std::time::Duration;
use support::{BoxError, GAME_SESSION, OWN, envelope, field, message, run, scalar};
use tokio::io::DuplexStream;

const DOOR: ActorPosition = ActorPosition {
    x: 6,
    y: 0,
    floor: 7,
};
const CAPABILITIES: &[u32] = &[4, 6, 11, 15, 18];

#[test]
fn captured_door_deltas_refresh_the_native_use_target_and_reject_stale_selections()
-> Result<(), BoxError> {
    run(|| async {
        let (mut session, mut peer) = admit_before_open(BEFORE).await?;
        let before = door_command(&session, 1629, 0)?;
        let bundle_digest = session
            .world_map_snapshot()
            .ok_or("initial map")?
            .header
            .bundle_digest;
        let serving = tokio::spawn(async move {
            for (ordinal, revision, delta) in [(7, 0, OPEN), (8, 1, CLOSE)] {
                let target = world_interaction::world_object::WorldObjectTarget {
                    placement: placement(bundle_digest),
                    expected_revision: revision,
                };
                let payload = world_interaction::world_object::encode_use_intent(&target)
                    .map_err(|error| format!("use target: {error:?}"))?;
                let request = message(&[
                    scalar(1, ordinal),
                    scalar(2, 2),
                    field(4, &payload),
                    field(16, &GAME_SESSION),
                ]);
                assert_eq!(read_frame(&mut peer).await?, envelope(7, 1, 0, &request));
                let sequence = 41 + (ordinal - 7) * 2;
                let reply = message(&[scalar(1, ordinal), scalar(2, 1), field(5, &[8, 1])]);
                write_frame(&mut peer, &envelope(8, 1, sequence, &reply)).await?;
                let payload = message(&[
                    scalar(1, 17),
                    scalar(2, ordinal - 6),
                    scalar(3, ordinal - 5),
                    scalar(4, 1),
                    field(5, delta),
                ]);
                write_frame(&mut peer, &envelope(9, 1, sequence + 1, &payload)).await?;
            }
            Ok::<_, BoxError>(peer)
        });

        assert_eq!(
            world_interaction::send(&mut session, &before).await?,
            "Use: completed"
        );
        await_map_delta(&mut session, 2).await?;
        let opened = door_command(&session, 1630, 1)?;
        assert_eq!(
            world_interaction::send(&mut session, &before).await?,
            "Target changed"
        );
        assert_eq!(session.next_command_id(), 8);

        assert_eq!(
            world_interaction::send(&mut session, &opened).await?,
            "Use: completed"
        );
        let _peer = serving.await??;
        await_map_delta(&mut session, 3).await?;
        let _closed = door_command(&session, 1629, 2)?;
        assert_eq!(
            world_interaction::send(&mut session, &opened).await?,
            "Target changed"
        );
        let stale_handle = Command {
            target: Target::Item(support::handle(40)),
            ..opened
        };
        assert_eq!(
            world_interaction::send(&mut session, &stale_handle).await?,
            "Target changed"
        );
        assert_eq!(session.next_command_id(), 9);
        Ok(())
    })
}

fn placement(bundle_digest: [u8; 32]) -> Vec<u8> {
    let mut placement = bundle_digest.to_vec();
    // The recorded bundle door is base ordinal 1 on native tile (6, 0, 7).
    placement.extend_from_slice(&[0, 0, 0, 6, 0, 0, 7, 1]);
    placement
}

fn door_command(
    session: &Session<DuplexStream>,
    appearance: u16,
    revision: u64,
) -> Result<Command, BoxError> {
    let map = session.world_map_snapshot().ok_or("current map")?;
    let door = map
        .tiles
        .iter()
        .find(|tile| tile.position == DOOR)
        .and_then(|tile| tile.items.get(1))
        .ok_or("current door")?;
    assert_eq!(door.appearance_id, appearance);
    let world_map::MapOrigin::BaseOrdinal {
        ordinal: 1,
        object_revision,
    } = door.origin
    else {
        return Err(format!("door has unexpected origin {:?}", door.origin).into());
    };
    assert_eq!(object_revision, revision);
    Ok(Command {
        action: Action::Use,
        target: Target::Object(world_interaction::world_object::WorldObjectTarget {
            placement: placement(map.header.bundle_digest),
            expected_revision: object_revision,
        }),
        selection: Some(Selection {
            position: DOOR,
            binding: Some((
                map.header.content_generation,
                map.header.bundle_digest,
                map.header.reset_epoch,
            )),
        }),
    })
}

async fn await_map_delta(
    session: &mut Session<DuplexStream>,
    revision: u64,
) -> Result<(), BoxError> {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let events = session.wait_for_events(Duration::from_secs(1)).await?;
            if events.iter().any(|event| {
                matches!(
                    event,
                    oteryn_session::SessionEvent::WorldMap(delta) if delta.new_revision == revision
                )
            }) {
                return Ok::<_, BoxError>(());
            }
        }
    })
    .await?
}

async fn admit_before_open(
    initial: &[u8],
) -> Result<(Session<DuplexStream>, DuplexStream), BoxError> {
    let map = world_map::decode_world_map_snapshot(initial)
        .map_err(|error| format!("recorded bundle snapshot: {error:?}"))?;
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let uuid = |marker| {
        let mut uuid = [marker; 16];
        uuid[6] = 0x70;
        uuid[8] = 0x80;
        uuid
    };
    let mut accepted = message(&[
        field(1, &GAME_SESSION),
        field(2, &uuid(2)),
        field(3, &uuid(3)),
        scalar(4, 1),
        scalar(6, 7),
        scalar(7, 1),
        scalar(8, 1),
        scalar(9, 1),
    ]);
    for capability in CAPABILITIES {
        accepted.extend(scalar(10, u64::from(*capability)));
    }
    write_frame(&mut peer, &envelope(2, 0, 0, &accepted)).await?;

    let position = message(&[scalar(1, 14), scalar(3, 14)]);
    let actor = message(&[
        scalar(1, 1),
        field(2, &OWN.identity),
        scalar(3, OWN.generation),
        field(4, &position),
        scalar(5, 1),
        scalar(6, 1),
        scalar(7, 100),
    ]);
    let spatial = message(&[
        field(1, &map.header.content_generation),
        field(2, &position),
        field(3, &OWN.identity),
        field(4, &actor),
    ]);
    let mut body = Vec::new();
    for (domain, kind, payload) in [(1, 2, spatial.as_slice()), (17, 1, initial)] {
        body.extend(field(
            1,
            &message(&[
                scalar(1, domain),
                scalar(2, 1),
                scalar(3, kind),
                field(4, payload),
            ]),
        ));
    }
    let begin = message(&[
        scalar(1, 1),
        scalar(2, 1),
        scalar(3, body.len() as u64),
        scalar(4, 40),
    ]);
    for (kind, payload) in [
        (11, begin),
        (12, message(&[scalar(1, 1), field(3, &body)])),
        (13, scalar(1, 1)),
    ] {
        write_frame(&mut peer, &envelope(kind, 1, 0, &payload)).await?;
    }
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&uuid(4))?,
            admission_material: b"fixture-grant",
            client_build_id: "m05-recorded-map",
            supported_capabilities: CAPABILITIES,
            deadline: Duration::from_secs(1),
        },
    )
    .await?;
    let _bootstrap = read_frame(&mut peer).await?;
    Ok((session, peer))
}

// Domain 17 payloads from the production Channel map projection in f_m05_door_route.rs.
const BEFORE: &[u8] = &[
    0x0a, 0x4a, 0x0a, 0x20, 0x51, 0x22, 0xeb, 0xb7, 0x9f, 0x74, 0x45, 0xcd, 0xfc, 0xf0, 0xab, 0xc3,
    0xd4, 0x3a, 0xa2, 0x9b, 0xef, 0x08, 0xfb, 0xc0, 0x0b, 0x45, 0x46, 0x91, 0x6b, 0xd3, 0xa3, 0x93,
    0x8d, 0xcf, 0x32, 0xbf, 0x12, 0x20, 0x2f, 0xca, 0xad, 0x29, 0x29, 0x87, 0x97, 0xda, 0x48, 0x07,
    0xce, 0x15, 0x3e, 0xad, 0xaf, 0x00, 0xae, 0x88, 0x85, 0x7e, 0xe0, 0x9e, 0xcf, 0x38, 0xe4, 0xb1,
    0xc4, 0x82, 0xa7, 0x72, 0x5e, 0x33, 0x22, 0x04, 0x08, 0x0e, 0x18, 0x0e, 0x12, 0x11, 0x0a, 0x04,
    0x08, 0x02, 0x18, 0x0e, 0x12, 0x06, 0x10, 0x01, 0x20, 0x00, 0x40, 0x01, 0x20, 0x96, 0x01, 0x12,
    0x11, 0x0a, 0x04, 0x08, 0x04, 0x18, 0x0e, 0x12, 0x06, 0x10, 0x01, 0x20, 0x00, 0x40, 0x01, 0x20,
    0x96, 0x01, 0x12, 0x11, 0x0a, 0x04, 0x08, 0x06, 0x18, 0x0e, 0x12, 0x06, 0x10, 0x01, 0x20, 0x00,
    0x40, 0x01, 0x20, 0x96, 0x01, 0x12, 0x11, 0x0a, 0x04, 0x08, 0x08, 0x18, 0x0e, 0x12, 0x06, 0x10,
    0x01, 0x20, 0x00, 0x40, 0x02, 0x20, 0x96, 0x01, 0x12, 0x19, 0x0a, 0x04, 0x08, 0x0a, 0x18, 0x0e,
    0x12, 0x06, 0x10, 0x01, 0x20, 0x00, 0x40, 0x01, 0x12, 0x06, 0x10, 0x01, 0x20, 0x01, 0x40, 0x03,
    0x20, 0x96, 0x01, 0x12, 0x1d, 0x0a, 0x04, 0x08, 0x0c, 0x18, 0x0e, 0x12, 0x06, 0x10, 0x01, 0x20,
    0x00, 0x40, 0x01, 0x12, 0x0a, 0x08, 0x96, 0x2d, 0x10, 0x01, 0x20, 0x01, 0x38, 0xdd, 0x0c, 0x20,
    0x96, 0x01, 0x12, 0x1e, 0x0a, 0x04, 0x08, 0x0e, 0x18, 0x0e, 0x12, 0x06, 0x10, 0x01, 0x20, 0x00,
    0x40, 0x01, 0x12, 0x0b, 0x08, 0xf4, 0x8a, 0x01, 0x10, 0x01, 0x28, 0x01, 0x38, 0xd7, 0x17, 0x20,
    0x96, 0x01,
];
const OPEN: &[u8] = &[
    0x0a, 0x4a, 0x0a, 0x20, 0x51, 0x22, 0xeb, 0xb7, 0x9f, 0x74, 0x45, 0xcd, 0xfc, 0xf0, 0xab, 0xc3,
    0xd4, 0x3a, 0xa2, 0x9b, 0xef, 0x08, 0xfb, 0xc0, 0x0b, 0x45, 0x46, 0x91, 0x6b, 0xd3, 0xa3, 0x93,
    0x8d, 0xcf, 0x32, 0xbf, 0x12, 0x20, 0x2f, 0xca, 0xad, 0x29, 0x29, 0x87, 0x97, 0xda, 0x48, 0x07,
    0xce, 0x15, 0x3e, 0xad, 0xaf, 0x00, 0xae, 0x88, 0x85, 0x7e, 0xe0, 0x9e, 0xcf, 0x38, 0xe4, 0xb1,
    0xc4, 0x82, 0xa7, 0x72, 0x5e, 0x33, 0x22, 0x04, 0x08, 0x0e, 0x18, 0x0e, 0x12, 0x1f, 0x0a, 0x04,
    0x08, 0x0c, 0x18, 0x0e, 0x12, 0x06, 0x10, 0x01, 0x20, 0x00, 0x40, 0x01, 0x12, 0x0c, 0x08, 0xa2,
    0x2d, 0x10, 0x01, 0x20, 0x01, 0x38, 0xde, 0x0c, 0x48, 0x01, 0x20, 0x96, 0x01,
];
const CLOSE: &[u8] = &[
    0x0a, 0x4a, 0x0a, 0x20, 0x51, 0x22, 0xeb, 0xb7, 0x9f, 0x74, 0x45, 0xcd, 0xfc, 0xf0, 0xab, 0xc3,
    0xd4, 0x3a, 0xa2, 0x9b, 0xef, 0x08, 0xfb, 0xc0, 0x0b, 0x45, 0x46, 0x91, 0x6b, 0xd3, 0xa3, 0x93,
    0x8d, 0xcf, 0x32, 0xbf, 0x12, 0x20, 0x2f, 0xca, 0xad, 0x29, 0x29, 0x87, 0x97, 0xda, 0x48, 0x07,
    0xce, 0x15, 0x3e, 0xad, 0xaf, 0x00, 0xae, 0x88, 0x85, 0x7e, 0xe0, 0x9e, 0xcf, 0x38, 0xe4, 0xb1,
    0xc4, 0x82, 0xa7, 0x72, 0x5e, 0x33, 0x22, 0x04, 0x08, 0x0e, 0x18, 0x0e, 0x12, 0x1f, 0x0a, 0x04,
    0x08, 0x0c, 0x18, 0x0e, 0x12, 0x06, 0x10, 0x01, 0x20, 0x00, 0x40, 0x01, 0x12, 0x0c, 0x08, 0x96,
    0x2d, 0x10, 0x01, 0x20, 0x01, 0x38, 0xdd, 0x0c, 0x48, 0x02, 0x20, 0x96, 0x01,
];
