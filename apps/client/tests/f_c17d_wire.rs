//! Challenge hotkey and recorded cast/spatial replies through the client runtime.
#[path = "../../../crates/client-runtime/tests/support/world_item_actions.rs"]
mod support;

use oteryn_client::play::{PlayLink, PlayView, play_channel, run_session};
use oteryn_session::{
    ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntitiesDelta,
    WorldSpatialEntity, encode_world_spatial_entities_delta_with_item_handles, read_frame,
    write_frame,
};
use std::num::NonZeroU32;
use std::time::Duration;
use support::{BoxError, GAME_SESSION, ORIGIN, envelope, field, joined, message, run, scalar};

const RAT: EntityRef = EntityRef {
    identity: [8; 16],
    generation: 1,
};

#[test]
fn challenge_hotkey_reports_cast_and_refusal_while_monster_movement_stays_authoritative()
-> Result<(), BoxError> {
    run(|| async {
        tokio::time::timeout(Duration::from_secs(5), async {
            let (session, mut peer) = joined().await?;
            let mut view = PlayView::from_join(session.join_snapshot())?;
            let (link, commands, outbox) = play_channel();
            let worker = tokio::spawn(run_session(session, commands, outbox));
            let slot = NonZeroU32::new(5).ok_or("Challenge hotkey slot")?;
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
            let cast = [8, 9, 16, 1];
            let request = |id| {
                envelope(
                    7,
                    1,
                    0,
                    &message(&[
                        scalar(1, id),
                        scalar(2, 3),
                        field(4, &cast),
                        field(16, &GAME_SESSION),
                    ]),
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

            write_frame(&mut peer, &spatial_frame(41, 1, vec![rat], vec![])?).await?;
            wait_for(&mut view, &link, |_, link| {
                rat_position(link) == Some(ActorPosition { x: 2, ..ORIGIN })
            })
            .await?;
            assert!(link.spell_bar_bind(
                &["", "", "", "", "9", "", "", "", "", "", "", ""].map(str::to_owned)
            ));
            link.cast_spell_slot(slot);
            let first_cast = tokio::time::timeout(Duration::from_secs(2), read_frame(&mut peer))
                .await
                .map_err(|_| "Challenge hotkey sent no cast command")??;
            assert_eq!(first_cast, request(7));
            write_frame(&mut peer, &reply(7, 42, &[8, 1])).await?;
            let vitals = message(&[scalar(1, 100), scalar(2, 100), scalar(3, 10), scalar(4, 50)]);
            let vitals_delta =
                message(&[scalar(1, 3), scalar(3, 1), scalar(4, 1), field(5, &vitals)]);
            write_frame(&mut peer, &envelope(9, 1, 43, &vitals_delta)).await?;
            rat.position.x = 1;
            write_frame(&mut peer, &spatial_frame(44, 2, vec![], vec![rat])?).await?;
            wait_for(&mut view, &link, |view, link| {
                view.combat_status().ends_with("Spell cast")
                    && link.actor_vitals().map(|vitals| vitals.mana) == Some(10)
                    && rat_position(link) == Some(ActorPosition { x: 1, ..ORIGIN })
            })
            .await?;

            link.cast_spell_slot(slot);
            assert_eq!(read_frame(&mut peer).await?, request(8));
            write_frame(&mut peer, &reply(8, 45, &[8, 5])).await?;
            rat.position.x = 2;
            write_frame(&mut peer, &spatial_frame(46, 3, vec![], vec![rat])?).await?;
            wait_for(&mut view, &link, |view, link| {
                view.combat_status().ends_with("Not enough mana")
                    && rat_position(link) == Some(ActorPosition { x: 2, ..ORIGIN })
            })
            .await?;
            assert_eq!(link.actor_vitals().map(|vitals| vitals.mana), Some(10));
            assert_eq!(
                link.battle_panel().combat.and_then(|state| state.target),
                None
            );
            drop(peer);
            worker.await?;
            Ok(())
        })
        .await?
    })
}

fn rat_position(link: &PlayLink) -> Option<ActorPosition> {
    link.battle_panel()
        .visible_actors
        .into_iter()
        .find(|actor| actor.entity == RAT)
        .map(|actor| actor.position)
}

async fn wait_for(
    view: &mut PlayView,
    link: &PlayLink,
    condition: impl Fn(&PlayView, &PlayLink) -> bool,
) -> Result<(), BoxError> {
    loop {
        view.tick(link)
            .map_err(|end| format!("play ended: {end:?}"))?;
        if condition(view, link) {
            return Ok(());
        }
        tokio::task::yield_now().await;
    }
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
