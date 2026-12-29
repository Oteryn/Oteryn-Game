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

fn ok_button(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<(Entity, &Name), With<death_controls::Control>>()
        .iter(world)
        .find_map(|(entity, name)| (name.as_str() == "death.ok").then_some(entity))
}

fn death_window_open(app: &mut App) -> bool {
    let world = app.world_mut();
    world
        .query_filtered::<&Node, With<DeathOverlay>>()
        .iter(world)
        .any(|node| node.display != Display::None)
}

/// The protocol has no respawn request: the server moves and heals the player by itself, and
/// Ok is the player's consent on the client.
#[test]
fn ok_closes_the_death_window_at_the_temple_and_the_map_works_again() -> TestResult {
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
            client.shown("ok", ok_button)?;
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
            client.click("ok", ok_button)?;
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

/// Ok is taken at once, also before the server has brought the character back.
#[test]
fn ok_before_the_respawn_closes_the_window_and_play_goes_on_after_it() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, outbox| {
            outbox.push(vec![health(1, 150)?]);
            Ok(())
        })?;
        client.outbox.push(vec![health(2, 0)?]);
        client.wait("the death window", death_window_open)?;
        client.option_reads("Alas! Brave adventurer, you have met a sad fate.")?;
        client.option_reads("You are dead.")?;
        client.click("ok", ok_button)?;
        client.wait("the closed death window", |app| !death_window_open(app))?;
        assert!(
            blocked(&client.app)?,
            "the server has not respawned the player"
        );

        client.outbox.push(vec![health(3, 150)?]);
        client.wait("the accepted respawn", |app| {
            blocked(app).is_ok_and(|blocked| !blocked)
        })?;
        assert!(!death_window_open(&mut client.app), "it does not come back");
        Ok(())
    })
}

/// Whether the player still has to agree to the death.
fn blocked(app: &App) -> TestResult<bool> {
    let owner = app.world().non_send::<HostOwner>();
    let play = owner.play.as_ref().ok_or("play")?;
    Ok(play.view.death_modal_notice().is_some())
}

#[test]
fn auto_reconnect_accepts_the_death_two_seconds_later() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, outbox| {
            let mut preferences = owner.settings.preferences.clone();
            assert!(!preferences.game_window.auto_reconnect, "off by default");
            preferences.game_window.auto_reconnect = true;
            owner.settings.apply(preferences);
            outbox.push(vec![health(1, 150)?]);
            Ok(())
        })?;
        client.outbox.push(vec![health(2, 0)?, health(3, 150)?]);
        client.wait("the death window", death_window_open)?;
        let opened = std::time::Instant::now();
        while death_window_open(&mut client.app) {
            if opened.elapsed() > std::time::Duration::from_secs(20) {
                return Err("the death window stays open".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            client.app.update();
        }
        assert!(opened.elapsed() > std::time::Duration::from_millis(1500));
        assert!(!blocked(&client.app)?);
        Ok(())
    })
}
