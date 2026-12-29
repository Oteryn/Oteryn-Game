//! Dying and coming back at the temple with the pointer, in the whole client.
use super::*;
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, scenario},
    combat_input::PlayCommand,
};
use oteryn_renderer::TileCoord;
use oteryn_session::{
    ActorPosition, ActorVitals, AppliedDelta, SessionEvent, WorldSpatialObservation,
    test_support::wire::actor_spell,
};

const TEMPLE: ActorPosition = ActorPosition {
    x: 120,
    y: 100,
    floor: 7,
};

fn delta<T>(sequence: u64, value: T) -> AppliedDelta<T> {
    AppliedDelta {
        server_sequence: sequence,
        base_revision: sequence.saturating_sub(1),
        new_revision: sequence,
        value,
    }
}

/// The player's health as the client reads it from the server's bytes.
fn health(sequence: u64, health: u32) -> TestResult<SessionEvent> {
    let vitals = ActorVitals {
        health,
        max_health: 150,
        ..default()
    };
    let frame = actor_spell::encode_actor_vitals_delta(&vitals, false)
        .map_err(|error| format!("{error:?}"))?;
    let vitals = actor_spell::decode_actor_vitals_delta(&frame, false)
        .map_err(|error| format!("{error:?}"))?;
    Ok(SessionEvent::ActorVitals(delta(sequence, vitals)))
}

fn continue_button(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<(Entity, &Children), With<death_controls::Control>>()
        .iter(world)
        .find(|(_, children)| {
            children.iter().any(|child| {
                world
                    .get::<Text>(child)
                    .is_some_and(|text| text.0 == "Continue")
            })
        })
        .map(|(entity, _)| entity)
}

fn death_window_open(app: &mut App) -> bool {
    let world = app.world_mut();
    world
        .query_filtered::<&Node, With<DeathOverlay>>()
        .iter(world)
        .any(|node| node.display != Display::None)
}

/// The protocol has no respawn request: the server moves and heals the player by itself, and
/// Continue is the player's consent on the client.
#[test]
fn continue_closes_the_death_window_at_the_temple_and_the_map_works_again() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                outbox.bevy_target_walk_selected();
                outbox.push(vec![health(1, 150)?]);
                Ok(())
            })?;
            assert!(!death_window_open(&mut client.app), "alive");
            client.outbox.push(vec![health(2, 0)?]);
            client.wait("the death window", death_window_open)?;
            client.shown("continue", continue_button)?;
            let covered = client.tile_pixel(TileCoord::new(102, 101))?;
            assert!(
                client.click_world(covered).is_err(),
                "the death window covers the map"
            );

            client.outbox.push(vec![
                SessionEvent::WorldSpatial(delta(
                    3,
                    WorldSpatialObservation {
                        content_generation: [0; 32],
                        actor_position: TEMPLE,
                    },
                )),
                health(4, 150)?,
            ]);
            client.app.update();
            assert!(
                death_window_open(&mut client.app),
                "the player has not agreed yet"
            );
            client.click("continue", continue_button)?;
            client.wait("the closed death window", |app| !death_window_open(app))?;

            // The session drops what was queued for the lost life, then plays on.
            while client
                .outbox
                .bevy_next_death_query(&mut client.commands)
                .is_ok()
            {}
            let tile = TileCoord::new(TEMPLE.x + 2, TEMPLE.y + 1);
            let point = client.tile_pixel(tile)?;
            client.click_world(point)?;
            let goal = client.command("walk", |command| match command {
                PlayCommand::TargetWalk(goal) => Some(goal),
                _ => None,
            })?;
            assert_eq!(
                goal,
                ActorPosition {
                    x: tile.x,
                    y: tile.y,
                    floor: TEMPLE.floor,
                }
            );
        }
        Ok(())
    })
}
