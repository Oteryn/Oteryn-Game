//! The notification keys over the messages that the whole client draws from server frames.
use super::super::*;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use bevy::time::TimeUpdateStrategy;
use oteryn_session::test_support::wire::{
    DomainSnapshot,
    zones_nologout::{self, STATE_DOMAIN_SERVER_MESSAGES},
};

const BANNERS: &str = "CTRL+ALT+SHIFT+F10";
const POPUPS: &str = "CTRL+ALT+SHIFT+F11";
const DISMISS: &str = "CTRL+ALT+SHIFT+F12";
const STATUS: &str = "Your depot is full.";
const WARNING: &str = "Orcs are attacking the town!";

fn drawn(app: &mut App, area: Area) -> Option<String> {
    let world = app.world_mut();
    world
        .query::<(&ScreenArea, &Text)>()
        .iter(world)
        .find_map(|(slot, text)| (slot.0 == area).then(|| text.0.clone()))
}

/// The status line and the warning, as they stand on the screen.
fn both(app: &mut App) -> (Option<String>, Option<String>) {
    (drawn(app, Area::Bottom), drawn(app, Area::Center))
}

fn expect(client: &mut Client, what: &str, status: &str, warning: &str) -> TestResult {
    let expected = (Some(status.to_owned()), Some(warning.to_owned()));
    client.app.update();
    let seen = both(&mut client.app);
    if seen != expected {
        return Err(format!("{what}: {seen:?} instead of {expected:?}").into());
    }
    Ok(())
}

/// Puts the frame on the wire that the game server's `encode_server_message` writes.
fn send(live: &mut Live, base: u64, message: &ServerMessage) -> TestResult {
    let payload =
        zones_nologout::encode_server_message(message).map_err(|error| format!("{error:?}"))?;
    live.server
        .push(STATE_DOMAIN_SERVER_MESSAGES, base, 1, &payload)
}

/// Lets the start messages expire, then stops the game clock so that only a key can hide a line.
fn stop_the_clock(client: &mut Client) {
    for time in [Duration::from_secs(10), Duration::ZERO] {
        client
            .app
            .insert_resource(TimeUpdateStrategy::ManualDuration(time));
        client.app.update();
    }
}

#[test]
fn the_notification_keys_hide_restore_and_clear_the_drawn_lines() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = Live::new(
                size,
                &[6, zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1],
                &[DomainSnapshot {
                    domain_id: STATE_DOMAIN_SERVER_MESSAGES,
                    revision: 0,
                    snapshot_type: 1,
                    payload: zones_nologout::SERVER_MESSAGES_EMPTY_SNAPSHOT,
                }],
            )?;
            live.client.app.update();
            stop_the_clock(&mut live.client);
            send(&mut live, 0, &ServerMessage::StatusText(STATUS.into()))?;
            send(&mut live, 1, &ServerMessage::Warning(WARNING.into()))?;
            live.client.wait("the status line and the warning", |app| {
                both(app) == (Some(STATUS.into()), Some(WARNING.into()))
            })?;

            let client = &mut live.client;
            client.press_chord(BANNERS)?;
            expect(client, "banners off", "", WARNING)?;
            client.press_chord(BANNERS)?;
            expect(client, "banners on again", STATUS, WARNING)?;
            client.press_chord(POPUPS)?;
            expect(client, "popups off", STATUS, "")?;
            client.press_chord(POPUPS)?;
            expect(client, "popups on again", STATUS, WARNING)?;

            client.press_chord(DISMISS)?;
            expect(client, "cleared", "", "")?;
            expect(client, "a frame after the clear key", "", "")?;

            let next = "The depot has room again.";
            send(&mut live, 2, &ServerMessage::StatusText(next.into()))?;
            live.client.wait("the line after the clear key", |app| {
                both(app) == (Some(next.into()), Some(String::new()))
            })?;
        }
        Ok(())
    })
}
