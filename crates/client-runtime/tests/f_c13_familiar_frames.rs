#[path = "support/world_item_actions.rs"]
pub mod support;

use oteryn_client_runtime::spell::{SpellFeedback, cast_selected};
use oteryn_session::{
    CommandStatus, EntityDetail, EntityRef, SpellCastDisposition, StepDirection, read_frame,
    write_frame,
};
use std::num::NonZeroU32;
use std::time::Duration;
use support::{BoxError, GAME_SESSION, envelope, field, joined, message, run, scalar};
use tokio::io::DuplexStream;

const FAMILIAR: EntityRef = EntityRef {
    identity: [0x53; 16],
    generation: 2,
};
const RETURNED: EntityRef = EntityRef {
    generation: 3,
    ..FAMILIAR
};

#[test]
fn familiar_cast_visibility_removes_departed_generation_and_installs_returned_generation()
-> Result<(), BoxError> {
    run(|| async {
        let (mut session, mut peer) = joined().await?;
        let mut feedback = SpellFeedback::default();
        let server = tokio::spawn(async move {
            assert_eq!(
                read_frame(&mut peer).await?,
                envelope(
                    7,
                    1,
                    0,
                    &message(&[
                        vec![8, 7, 16, 3, 34, 4, 8, 23, 16, 1],
                        field(16, &GAME_SESSION),
                    ])
                )
            );
            write_frame(&mut peer, &envelope(8, 1, 41, &[8, 7, 16, 1, 42, 2, 8, 1])).await?;
            // ActorVitalsV1 after payment, followed by the authoritative creature appearance.
            let vitals = message(&[
                scalar(1, 500),
                scalar(2, 500),
                scalar(3, 900),
                scalar(4, 3_900),
            ]);
            delta(&mut peer, 42, 3, 0, 1, &vitals).await?;
            delta(&mut peer, 43, 1, 1, 2, &appearance(FAMILIAR)).await?;
            Ok::<_, BoxError>(peer)
        });

        let cast = cast_selected(
            &mut session,
            &mut feedback,
            NonZeroU32::new(23).ok_or("familiar spell index in fixture")?,
            false,
        )
        .await?;
        assert_eq!(cast.command_id, 7);
        assert_eq!(cast.status, CommandStatus::Accepted);
        assert_eq!(cast.disposition, SpellCastDisposition::Cast);
        assert_eq!(feedback.text(), Some("Spell cast"));
        assert_eq!(session.actor_vitals().ok_or("cast vitals")?.mana, 900);
        let mut peer = server.await??;
        wait_for_spatial_frame(&mut session, 43).await?;
        let entities = session.world_entities().ok_or("cast entities")?;
        assert_eq!(
            entities
                .others()
                .map(|actor| actor.entity)
                .collect::<Vec<_>>(),
            [FAMILIAR]
        );
        assert_eq!(
            entities.get(&FAMILIAR).ok_or("familiar sprite")?.detail,
            EntityDetail::Actor {
                direction: StepDirection::North,
                appearance_ref: 21,
                health_percent: 100
            },
        );

        let departure = world_change(field(5, &reference(FAMILIAR)));
        delta(&mut peer, 44, 1, 2, 2, &departure).await?;
        wait_for_spatial_frame(&mut session, 44).await?;
        assert_eq!(
            session
                .world_entities()
                .ok_or("departure entities")?
                .others()
                .count(),
            0
        );

        delta(&mut peer, 45, 1, 3, 2, &appearance(RETURNED)).await?;
        wait_for_spatial_frame(&mut session, 45).await?;
        let entities = session.world_entities().ok_or("return entities")?;
        assert_eq!(
            entities
                .others()
                .map(|actor| actor.entity)
                .collect::<Vec<_>>(),
            [RETURNED]
        );
        assert!(entities.get(&FAMILIAR).is_none());
        assert_eq!(
            entities
                .get(&RETURNED)
                .ok_or("returned familiar sprite")?
                .detail,
            EntityDetail::Actor {
                direction: StepDirection::North,
                appearance_ref: 21,
                health_percent: 100
            },
        );
        Ok(())
    })
}

fn reference(entity: EntityRef) -> Vec<u8> {
    message(&[field(1, &entity.identity), scalar(2, entity.generation)])
}

fn appearance(entity: EntityRef) -> Vec<u8> {
    let actor = message(&[
        scalar(1, 2),
        field(2, &entity.identity),
        scalar(3, entity.generation),
        field(4, &scalar(1, 1)),
        scalar(5, 1),
        scalar(6, 21),
        scalar(7, 100),
    ]);
    world_change(field(3, &actor))
}

fn world_change(change: Vec<u8>) -> Vec<u8> {
    message(&[field(1, &[1; 32]), field(2, &[]), change])
}

async fn delta(
    peer: &mut DuplexStream,
    sequence: u64,
    domain: u64,
    base: u64,
    kind: u64,
    body: &[u8],
) -> Result<(), BoxError> {
    let payload = message(&[
        scalar(1, domain),
        scalar(2, base),
        scalar(3, base + 1),
        scalar(4, kind),
        field(5, body),
    ]);
    write_frame(peer, &envelope(9, 1, sequence, &payload)).await?;
    Ok(())
}

async fn wait_for_spatial_frame(
    session: &mut oteryn_session::Session<DuplexStream>,
    sequence: u64,
) -> Result<(), BoxError> {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let events = session.wait_for_events(Duration::from_secs(5)).await?;
            if events.into_iter().any(|event| {
                matches!(event, oteryn_session::SessionEvent::WorldSpatialEntities(delta)
                    if delta.server_sequence == sequence)
            }) {
                return Ok::<_, BoxError>(());
            }
        }
    })
    .await?
}
