//! A creature hides its values until the first stage, and Track Kills puts it into the tracker,
//! in the whole client.
use super::*;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    ui::toolbar::grid::ControlButton,
};
use oteryn_client_runtime::cyclopedia_tracker::{TrackerEntry, TrackerSnapshot, encode_snapshot};
use oteryn_session::CommandStatus;

const FROG: &str = "oteryn:creature.frog";
const THRESHOLDS: [u32; 3] = [10, 20, 30];
/// The form of `charm_progression::catalogue::details` of the server, which always sends all of it.
const DETAIL: &str = "Health: 20\r\nSpeed: 60\r\nDiscovery thresholds: [10, 20, 30]\r\n\
    Experience: 7\r\nArmor: 3\r\nResistance Fire: 110/100%\r\n\
    Loot (base content chances, before session modifiers):\r\nGold coin: 1-2, 10000 ppm\r\n";

fn control(app: &mut App, kind: Kind) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| (control.kind == kind).then_some(entity))
}

fn press(client: &mut Client, what: &str, kind: Kind) -> TestResult {
    client.wait(what, |app| enabled(app, kind).unwrap_or(false))?;
    client.click_scrolled(what, |app| control(app, kind))
}

fn tracked(app: &mut App) -> bool {
    control(app, Kind::TrackKills)
        .is_some_and(|entity| app.world().get::<bevy::ui::Checked>(entity).is_some())
}

/// The next Bestiary request, which has these bytes.
fn request(client: &mut Client, expected: &[u8]) -> TestResult<FeatureCommand> {
    let command = client.command("Bestiary request", |command| match command {
        PlayCommand::Feature(command) if command.kind == 84 => Some(command),
        _ => None,
    })?;
    assert_eq!((command.capability, &*command.payload), (67, expected));
    Ok(command)
}

fn reply(status: CommandStatus, payload: Vec<u8>) -> GatedCommandResult {
    GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status,
        payload,
    }
}

fn answer_page(client: &Client, command: &FeatureCommand, page: &wire::Page) -> TestResult {
    let payload = wire::encode_page(page).map_err(|error| format!("{error:?}"))?;
    client
        .outbox
        .bevy_bestiary_result(command, &reply(CommandStatus::Accepted, payload));
    Ok(())
}

/// Answers the query of the player's progress: this many frogs were killed.
fn answer_progress(client: &mut Client, kills: u32) -> TestResult {
    let query = progression::encode_charm_progression_with_totals(
        &progression::CharmProgressionAction::Query,
    )
    .map_err(|error| format!("{error:?}"))?;
    let query = request(client, &query)?;
    let payload =
        progression::encode_charm_progression_reply(&progression::CharmProgressionReply {
            totals: None,
            outcome: progression::CharmProgressionOutcome::Query,
            fee_gold: 0,
            bestiary: vec![progression::bestiary::BestiaryRaceProgress {
                race: std::num::NonZeroU32::new(9).ok_or("race")?,
                kill_count: kills,
                kill_thresholds: THRESHOLDS,
            }],
            charms: Default::default(),
        })
        .map_err(|error| format!("{error:?}"))?;
    client
        .outbox
        .bevy_bestiary_result(&query, &reply(CommandStatus::Accepted, payload));
    Ok(())
}

fn page(card: wire::Card) -> wire::Page {
    wire::Page {
        next: None,
        categories: vec!["Amphibic".into()],
        cards: vec![card],
    }
}

fn frog(detail: &str) -> wire::Card {
    wire::Card {
        race: 9,
        name: "Frog".into(),
        category: "Amphibic".into(),
        outfit_look_type: 224,
        detail: detail.into(),
        tracker_key: (!detail.is_empty()).then(|| FROG.into()),
        ..Default::default()
    }
}

/// Opens the frog's tile and serves its values.
fn open_frog(client: &mut Client) -> TestResult {
    press(client, "the frog's tile", Kind::Select(9))?;
    let detail = request(client, &[255, 1, 0, 0, 9, 0, 0, 1, 2])?;
    answer_page(client, &detail, &page(frog(DETAIL)))
}

/// The next request of the Bestiary tracker, which has these bytes.
fn tracker_request(client: &mut Client, expected: &[u8]) -> TestResult {
    let payload = client.command("tracker request", |command| match command {
        PlayCommand::Feature(command) if (command.capability, command.kind) == (197, 383) => {
            Some(command.payload)
        }
        _ => None,
    })?;
    assert_eq!(payload, expected);
    Ok(())
}

/// `gameplay_transport::cyclopedia_tracker` of the server answers with the whole tracker.
fn answer_tracker(client: &Client, entries: Vec<TrackerEntry>) -> TestResult {
    let snapshot = TrackerSnapshot {
        boss: false,
        entries,
    };
    let payload = encode_snapshot(&snapshot).ok_or("tracker")?;
    client
        .outbox
        .bevy_cyclopedia_tracker_result(&reply(CommandStatus::Accepted, payload));
    Ok(())
}

#[test]
fn a_creature_is_tracked_and_shows_its_values_from_the_first_stage() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                outbox.bevy_bestiary_initialize();
                outbox.bevy_cyclopedia_tracker_initialize();
                Ok(())
            })?;
            client.click("Bestiary Tracker", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &ControlButton)>()
                    .iter(world)
                    .find_map(|(entity, button)| {
                        matches!(button, ControlButton::Grid(control)
                            if control.id() == "bestiary_tracker")
                        .then_some(entity)
                    })
            })?;
            tracker_request(&mut client, &[])?;
            answer_tracker(&client, vec![])?;

            client.link()?.charm_progression_open();
            answer_progress(&mut client, 3)?;
            let creatures = request(&mut client, &[255, 1, 0, 0, 0, 0, 0, 1])?;
            answer_page(&client, &creatures, &page(frog("")))?;
            let charms = request(&mut client, &[254, 1, 0])?;
            answer_page(&client, &charms, &wire::Page::default())?;

            open_frog(&mut client)?;
            client.wait("the frog before its first stage", |app| {
                let text = labels(app);
                text.contains("Stage 1: 3/10 in progress")
                    && text.contains("locked by discovery progress")
            })?;
            let text = labels(&mut client.app);
            for hidden in [
                "Health: 20",
                "Experience: 7",
                "Resistance Fire",
                "Gold coin",
            ] {
                assert!(!text.contains(hidden), "{hidden} shows too early: {text}");
            }

            let add = [&[1][..], FROG.as_bytes()].concat();
            press(&mut client, "Track Kills", Kind::TrackKills)?;
            tracker_request(&mut client, &add)?;
            client
                .outbox
                .bevy_cyclopedia_tracker_result(&reply(CommandStatus::Rejected, vec![]));
            client.wait("the refusal", |app| {
                let text = labels(app);
                text.contains("The server refused the tracker action")
                    && !text.contains("frog: 3/30 kills")
                    && enabled(app, Kind::TrackKills).unwrap_or(false)
                    && !tracked(app)
            })?;
            press(&mut client, "Track Kills", Kind::TrackKills)?;
            tracker_request(&mut client, &add)?;
            answer_tracker(
                &client,
                vec![TrackerEntry {
                    creature_key: FROG.into(),
                    kill_count: 3,
                    thresholds: THRESHOLDS,
                    completed: false,
                }],
            )?;
            client.wait("the tracked frog", |app| {
                tracked(app) && labels(app).contains("frog: 3/30 kills")
            })?;

            press(&mut client, "Refresh progress", Kind::Progress)?;
            answer_progress(&mut client, 10)?;
            open_frog(&mut client)?;
            client.wait("the frog after its first stage", |app| {
                let text = labels(app);
                text.contains("Stage 1: 10/10 complete")
                    && text.contains("Health: 20")
                    && text.contains("Experience: 7")
            })?;
            let text = labels(&mut client.app);
            for hidden in ["Resistance Fire", "Gold coin"] {
                assert!(!text.contains(hidden), "{hidden} shows too early: {text}");
            }
        }
        Ok(())
    })
}
