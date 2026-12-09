//! Challenge hotkey and recorded cast/spatial replies through the client runtime.
#[path = "support/world_item_actions.rs"]
mod support;

use oteryn_client_runtime::combat::{CombatCommand, CombatReport, run_combat};
use oteryn_client_runtime::spell::SpellFeedback;
use oteryn_session::{
    ActorPosition, EntityDetail, EntityKind, EntityRef, SpellCastDisposition, StepDirection,
    WorldSpatialEntitiesDelta, WorldSpatialEntity,
    encode_world_spatial_entities_delta_with_item_handles, read_frame, write_frame,
};
use std::num::NonZeroU32;
use std::time::Duration;
use support::{BoxError, ORIGIN, envelope, field, joined, message, run, scalar};

const RAT: EntityRef = EntityRef {
    identity: [8; 16],
    generation: 1,
};

#[test]
fn challenge_hotkey_reports_cast_and_refusal_while_monster_movement_stays_authoritative()
-> Result<(), BoxError> {
    run(|| async {
        tokio::time::timeout(Duration::from_secs(5), async {
            let (mut session, mut peer) = joined().await?;
            // The wire fixture binds Challenge to slot 9.
            let challenge = CombatCommand::Cast(NonZeroU32::new(9).ok_or("Challenge slot")?);
            let mut feedback = SpellFeedback::default();
            let mut rat = WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: EntityKind::Creature,
                entity: RAT,
                position: ActorPosition { x: 2, ..ORIGIN },
                detail: EntityDetail::Actor {
                    direction: StepDirection::West,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            };
            let server = tokio::spawn(async move {
                write_frame(&mut peer, &spatial_frame(41, 1, vec![rat], vec![])?).await?;
                let cast = [8, 9, 16, 1];
                let request = |id| {
                    envelope(
                        7,
                        1,
                        0,
                        &message(&[scalar(1, id), scalar(2, 3), field(4, &cast)]),
                    )
                };
                let reply = |id, sequence, result: &[u8]| {
                    envelope(
                        8,
                        1,
                        sequence,
                        &message(&[scalar(1, id), scalar(2, 1), field(5, result)]),
                    )
                };
                assert_eq!(read_frame(&mut peer).await?, request(7));
                write_frame(&mut peer, &reply(7, 42, &[8, 1])).await?;
                let vitals =
                    message(&[scalar(1, 100), scalar(2, 100), scalar(3, 10), scalar(4, 50)]);
                let vitals_delta =
                    message(&[scalar(1, 3), scalar(3, 1), scalar(4, 1), field(5, &vitals)]);
                write_frame(&mut peer, &envelope(9, 1, 43, &vitals_delta)).await?;
                rat.position.x = 1;
                write_frame(&mut peer, &spatial_frame(44, 2, vec![], vec![rat])?).await?;
                assert_eq!(read_frame(&mut peer).await?, request(8));
                write_frame(&mut peer, &reply(8, 45, &[8, 5])).await?;
                rat.position.x = 2;
                write_frame(&mut peer, &spatial_frame(46, 3, vec![], vec![rat])?).await?;
                Ok::<_, BoxError>(peer)
            });
            let position = |session: &oteryn_session::Session<tokio::io::DuplexStream>| {
                session
                    .visible_appearances()
                    .into_iter()
                    .find(|entry| entry.entity.entity == RAT)
                    .map(|entry| entry.entity.position)
            };
            session.wait_for_events(Duration::from_secs(1)).await?;
            assert_eq!(position(&session), Some(ActorPosition { x: 2, ..ORIGIN }));
            assert_eq!(
                run_combat(&mut session, &mut feedback, challenge).await?,
                CombatReport::Cast(SpellCastDisposition::Cast)
            );
            assert_eq!(feedback.text(), Some("Spell cast"));
            assert_eq!(session.actor_vitals().map(|vitals| vitals.mana), Some(10));
            session.wait_for_events(Duration::from_secs(1)).await?;
            assert_eq!(position(&session), Some(ActorPosition { x: 1, ..ORIGIN }));
            assert_eq!(
                run_combat(&mut session, &mut feedback, challenge).await?,
                CombatReport::Cast(SpellCastDisposition::NotEnoughMana)
            );
            assert_eq!(feedback.text(), Some("Not enough mana"));
            assert_eq!(session.actor_vitals().map(|vitals| vitals.mana), Some(10));
            session.wait_for_events(Duration::from_secs(1)).await?;
            assert_eq!(position(&session), Some(ActorPosition { x: 2, ..ORIGIN }));
            assert_eq!(session.combat_state().and_then(|state| state.target), None);
            let _peer = server.await??;
            Ok(())
        })
        .await?
    })
}

fn spatial_frame(
    sequence: u64,
    revision: u64,
    enter: Vec<WorldSpatialEntity>,
    update: Vec<WorldSpatialEntity>,
) -> Result<Vec<u8>, BoxError> {
    let delta = encode_world_spatial_entities_delta_with_item_handles(&WorldSpatialEntitiesDelta {
        content_generation: [1; 32],
        actor_position: ORIGIN,
        enter,
        update,
        leave: vec![],
    })
    .map_err(|error| format!("spatial update: {error:?}"))?;
    Ok(envelope(
        9,
        1,
        sequence,
        &message(&[
            scalar(1, 1),
            scalar(2, revision),
            scalar(3, revision + 1),
            scalar(4, 2),
            field(5, &delta),
        ]),
    ))
}
