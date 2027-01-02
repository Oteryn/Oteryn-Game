//! The second boss is tracked from its card, counts a kill and leaves the tracker by the
//! menu of its row; a click on a row opens the boss.
use super::{batch24_slot::BOSSES, *};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::{
        cyclopedia_tracker::window_cases::row,
        live_client_tests::{
            batch17_script::{Answer, Played, fault},
            batch33_window::texts_in,
            texts,
        },
    },
};
use oteryn_client_runtime::{
    boss_encounter::{
        CAPABILITY_BOSS_ENCOUNTER_V1,
        catalogue::{Entry, Page},
    },
    cyclopedia_tracker::{
        CAPABILITY_CYCLOPEDIA_TRACKER_V1, COMMAND_TYPE_BOSSTIARY_TRACKER,
        DELTA_TYPE_CYCLOPEDIA_TRACKER_V1, SNAPSHOT_TYPE_CYCLOPEDIA_TRACKER_V1,
        STATE_DOMAIN_CYCLOPEDIA_TRACKER, TrackerEntry, TrackerSnapshot, encode_domain_snapshot,
        encode_snapshot,
    },
};
use oteryn_session::test_support::wire::DomainSnapshot;

const TRACKER: &str = "bosstiary_tracker.window";
const KIND: u32 = COMMAND_TYPE_BOSSTIARY_TRACKER;

fn tracked(boss: bool, entries: &[(usize, u32)]) -> TrackerSnapshot {
    TrackerSnapshot {
        boss,
        entries: entries
            .iter()
            .map(|&(index, kill_count)| TrackerEntry {
                creature_key: BOSSES[index].0.into(),
                kill_count,
                thresholds: [5, 10, 20],
                completed: false,
            })
            .collect(),
    }
}

/// The page of the bosses with a credited kill, as the Bosstiary query (133) answers it.
fn catalogue() -> Result<Answer, String> {
    let page = Page {
        next: None,
        points: 20,
        entries: BOSSES
            .map(|(key, name)| Entry {
                key: key.into(),
                name: name.into(),
                category: 1,
                kills: 5,
                thresholds: [5, 10, 20],
                points: [10, 30, 60],
                look: 1,
                object: false,
            })
            .into(),
    };
    page.encode()
        .map(Answer::accept)
        .ok_or_else(|| "catalogue".into())
}

/// `gameplay_transport/cyclopedia_tracker.rs` of dispatch-progression answers with the whole
/// tracker; the first try to add and the first to remove a boss are refused.
fn server() -> impl FnMut(u32, &[u8]) -> Result<Answer, String> + Send + 'static {
    let mut second = false;
    let mut refusals = [true; 2];
    move |kind, payload| match (kind, payload) {
        (133, payload) if payload.starts_with(b"BCT1") => catalogue(),
        (KIND, payload) => {
            if let Some(&add) = payload.first() {
                if std::mem::take(&mut refusals[usize::from(add)]) {
                    return Ok(Answer::reject(Vec::new()));
                }
                second = add == 1;
            }
            let rows: &[(usize, u32)] = if second { &[(0, 5), (1, 5)] } else { &[(0, 5)] };
            encode_snapshot(&tracked(true, rows))
                .map(Answer::accept)
                .ok_or_else(|| fault("tracker"))
        }
        _ => Ok(Answer::reject(Vec::new())),
    }
}

/// The Track box of the second boss's card.
fn toggle(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &TrackToggle)>()
        .iter(world)
        .find_map(|(entity, toggle)| (toggle.key == BOSSES[1].0).then_some(entity))
}

/// Asks the menu of the second boss's row to stop the tracking.
fn stop(played: &mut Played) -> TestResult {
    let second = |app: &mut App| row(app, true, "Maxxenius");
    played.client.scroll_sidebar_to("the row", second)?;
    played.client.player_right_click("the row", second)?;
    played.client.choose("stop Tracking Maxxenius")
}

/// Waits for the kills beside each name.
fn rows(played: &mut Played, what: &str, first: &str, second: Option<&str>) -> TestResult {
    let line = |app: &App, entity| {
        app.world()
            .get::<Children>(entity)
            .and_then(|children| children.first())
            .map(|line| texts(app.world(), *line))
    };
    let reads = |app: &mut App, name: &str, kills: &str| {
        row(app, true, name)
            .and_then(|entity| line(app, entity))
            .is_some_and(|text| text.contains(name) && text.contains(kills))
    };
    played.client.wait(what, |app| {
        reads(app, "Faceless Bane", first)
            && match second {
                Some(kills) => reads(app, "Maxxenius", kills),
                None => row(app, true, "Maxxenius").is_none(),
            }
    })
}

fn refused_shown(played: &mut Played) -> TestResult {
    played.client.wait("the refusal", |app| {
        texts_in(app, TRACKER).contains("The server refused the tracker action")
    })
}

#[test]
fn the_second_boss_is_tracked_counts_a_kill_and_is_stopped() -> TestResult {
    scenario(|| {
        let joined = encode_domain_snapshot(&tracked(false, &[]), &tracked(true, &[(0, 5)]))
            .ok_or("trackers")?;
        let change = |action: u8| [&[action][..], BOSSES[1].0.as_bytes()].concat();
        for size in SIZES {
            let mut played = Played::new(
                size,
                &[
                    6,
                    CAPABILITY_BOSS_ENCOUNTER_V1,
                    CAPABILITY_CYCLOPEDIA_TRACKER_V1,
                ],
                &[DomainSnapshot {
                    domain_id: STATE_DOMAIN_CYCLOPEDIA_TRACKER,
                    revision: 1,
                    snapshot_type: SNAPSHOT_TYPE_CYCLOPEDIA_TRACKER_V1,
                    payload: &joined,
                }],
                server(),
            )?;
            played.open("bosstiary_tracker")?;
            assert!(played.sent(KIND)?.is_empty());
            rows(&mut played, "the first boss", "5/20", None)?;

            played.open("bosstiary")?;
            for refused in [true, false] {
                played.client.wait("the box on the card", |app| {
                    toggle(app).is_some_and(|button| {
                        app.world()
                            .get::<bevy::ui::InteractionDisabled>(button)
                            .is_none()
                    })
                })?;
                played.client.click_scrolled("Track", toggle)?;
                assert_eq!(played.sent(KIND)?, change(1));
                if refused {
                    refused_shown(&mut played)?;
                }
            }
            let first = "5/20";
            rows(&mut played, "both", first, Some("5/20"))?;
            played.client.click("Close", |app| {
                let world = app.world_mut();
                world
                    .query_filtered::<Entity, With<cyclopedia_frame::Close>>()
                    .iter(world)
                    .next()
            })?;

            // `connection/serve/cyclopedia_tracker.rs` pushes the tracker after a credited kill.
            let killed = encode_snapshot(&tracked(true, &[(0, 5), (1, 6)])).ok_or("kill")?;
            played.push(
                STATE_DOMAIN_CYCLOPEDIA_TRACKER,
                1,
                DELTA_TYPE_CYCLOPEDIA_TRACKER_V1,
                killed,
            )?;
            rows(&mut played, "kill", first, Some("6/20"))?;

            stop(&mut played)?;
            assert_eq!(played.sent(KIND)?, change(0));
            refused_shown(&mut played)?;
            rows(&mut played, "kept", first, Some("6/20"))?;
            stop(&mut played)?;
            assert_eq!(played.sent(KIND)?, change(0));
            rows(&mut played, "gone", first, None)?;

            // A click on the other boss opens its page.
            let faceless = |app: &mut App| row(app, true, "Faceless Bane");
            played.client.scroll_sidebar_to("the boss", faceless)?;
            played.client.click("the boss", faceless)?;
            played.wait("the page of the boss", |app| {
                matches!(&app.world().resource::<State>().model, Some(Model::Gallery(gallery))
                    if gallery.cards.iter().any(|card| card.boss.name == BOSSES[0].1))
            })?;
        }
        Ok(())
    })
}
