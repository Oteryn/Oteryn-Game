//! The Bestiary by the player's mouse and keys in the whole client, at both window sizes.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::PlayerKey, scenario},
    game_ui::{
        cyclopedia_navigation::{Destination, Subject, SubjectButton},
        live_client_tests::batch17_script::{Answer, Played, fault},
    },
};
use bevy::input::{ButtonState, keyboard::Key};
use oteryn_client_runtime::charm_progression::catalogue::quick_loot as quick;
use oteryn_client_ui::quick_loot as loot;
use std::num::NonZeroU32;

/// Quick Looting's command.
const LOOT: u32 = 114;
/// Session, Bestiary, tracker of the kills and the item definitions of the drops.
const CAPABILITIES: [u32; 5] = [4, 6, 67, 98, 609];

fn serve(book: &Book, kind: u32, payload: &[u8]) -> std::result::Result<Answer, String> {
    match kind {
        84 if payload.starts_with(&[255, 4]) => {
            let request = quick::decode_request(payload).map_err(fault)?;
            quick::Page {
                catalogue: book.page(request),
                references: vec![NonZeroU32::new(42), None, None],
            }
            .encode()
            .map(Answer::accept)
            .map_err(fault)
        }
        84 => (book.answer(payload))
            .map(Answer::accept)
            .map_err(|error| error.to_string()),
        LOOT => loot::encode_quick_loot_result(&loot::QuickLootResult {
            items: vec![],
            committed_corpse_count: None,
        })
        .map(Answer::accept)
        .map_err(fault),
        _ => Ok(Answer::reject(Vec::new())),
    }
}

/// Sixteen creatures; the player finished the frog and killed no other.
fn many() -> Result<Book> {
    let mut book = Book::new(30)?;
    book.cards = (1..=16)
        .map(|race| match race {
            9 => creature(9, "Frog"),
            _ => creature(race, &format!("Creature{race}")),
        })
        .collect();
    Ok(book)
}

fn open(size: [u32; 2], refuse: bool) -> TestResult<Played> {
    let book = many()?;
    let mut refuse = refuse;
    let mut played = Played::new(size, &CAPABILITIES, &[], move |kind, payload| {
        if kind == LOOT && std::mem::take(&mut refuse) {
            return Ok(Answer::reject(Vec::new()));
        }
        serve(&book, kind, payload)
    })?;
    open_bestiary(&mut played)?;
    Ok(played)
}

fn open_bestiary(played: &mut Played) -> TestResult {
    played.open("cyclopedia")?;
    let world = |app: &mut App| {
        let world = app.world_mut();
        world
            .query::<(Entity, &SubjectButton)>()
            .iter(world)
            .find_map(|(entity, button)| {
                (button.from == Subject::Character
                    && button.to == Destination::Open(Subject::Bestiary))
                .then_some(entity)
            })
    };
    played.client.click("Bestiary", world)
}

fn press(played: &mut Played, act: &Act) -> TestResult {
    let what = format!("{act:?}");
    played.client.click(&what, |app| control(app, act))
}

/// The visible text that is exactly this.
fn text(app: &mut App, text: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Text, &InheritedVisibility)>()
        .iter(world)
        .find_map(|(entity, value, shown)| (value.0 == text && shown.get()).then_some(entity))
}

fn search(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<CreatureSearch>>()
        .iter(world)
        .next()
}

fn drop_tile(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<LootTile>>()
        .iter(world)
        .next()
}

/// The pages of single creatures the client asked for.
fn opened(played: &Played) -> usize {
    (played.unread(84).iter())
        .filter(|payload| payload.starts_with(&[255, 4]))
        .count()
}

#[test]
fn the_player_opens_a_class_turns_its_pages_and_opens_only_a_known_creature() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = open(size, false)?;
            // The first page is the classes with what the player knows of them.
            played.wait("the counts of the class", |app| {
                line(app, "Total: 16") && line(app, "Known: 1")
            })?;
            assert!(!line(&mut played.client.app, "Unknown"));
            press(&mut played, &Act::Category("Amphibic".into()))?;
            played.wait("the first page", |app| line(app, "1 / 2"))?;
            assert!(!enabled(
                &mut played.client.app,
                &Act::Page { forward: false }
            ));

            // A creature never killed is an outline that takes no click.
            let (_, place) = (played.client).shown("Unknown", |app| text(app, "Unknown"))?;
            played
                .client
                .player_click_at(place.center() + Vec2::new(0., 40.))?;
            for _ in 0..5 {
                played.client.app.update();
            }
            assert!(line(&mut played.client.app, "1 / 2"));
            assert_eq!(opened(&played), 0);

            press(&mut played, &Act::Page { forward: true })?;
            played.wait("the second page", |app| line(app, "2 / 2"))?;
            assert!(!enabled(
                &mut played.client.app,
                &Act::Page { forward: true }
            ));
            press(&mut played, &Act::Page { forward: false })?;
            press(&mut played, &Act::Creature(9))?;
            played.wait("the frog's page", |app| {
                line(app, "Health:") && line(app, "20")
            })?;
            assert_eq!(opened(&played), 1);
            press(&mut played, &Act::Back)?;
            played.wait("the class again", |app| line(app, "1 / 2"))?;
            played.client.click("Close", close)?;
            played.wait("the closed window", |app| search(app).is_none())?;
        }
        Ok(())
    })
}

#[test]
fn the_player_searches_by_typing_and_keeps_the_loot_list_with_the_menu_of_a_drop() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = open(size, true)?;
            played.wait("the whole list", |app| line(app, "Total: 16"))?;
            // A search that finds nothing known stays in the grid.
            played
                .client
                .option_type("the creature search", search, "creature1")?;
            press(&mut played, &Act::Find)?;
            played.wait("the found creatures", |app| {
                line(app, "Unknown") && line(app, "1 / 1")
            })?;
            played
                .client
                .option_type("the creature search", search, "FRO")?;
            (played.client.link()?).analyser_restore_settings(
                serde_json::json!({"loot_prices": {"42": ["Own", 5_000]}}),
            );
            played.client.player_key(PlayerKey::ENTER)?;
            played.wait("the frog's page", |app| drop_tile(app).is_some())?;
            // The drop is drawn in the frame of its value.
            let tile = drop_tile(&mut played.client.app).ok_or("the drop")?;
            assert_eq!(
                crate::bevy_shell::game_ui::item_facts::pictures_in(&played.client.app, tile),
                Vec::from_iter(crate::play::PlayLink::definition_appearance(42))
            );
            assert!(played.client.app.world().get::<Outline>(tile).is_some());

            // The first try is refused, so the drop stays off the list.
            let add = "Add to Loot List (skipped loot)";
            // The first accepted change tells which list is in use, so the menu names it no more.
            let remove = "Remove from Loot List";
            let add_again = "Add to Loot List";
            let mut last = Vec::new();
            for asked in [add, add, remove] {
                played.client.option_press("the drop", drop_tile)?;
                played.client.choose(asked)?;
                last = played.sent(LOOT)?;
                played.wait("the answer", |app| {
                    text(app, asked).is_none()
                        && app
                            .world()
                            .non_send::<HostOwner>()
                            .play
                            .as_ref()
                            .is_some_and(|play| play.link.discovery_panel().loot.pending.is_none())
                })?;
            }
            let expected = loot::encode_quick_loot_request(&loot::QuickLootRequest {
                action: loot::QuickLootAction::FilterRemove,
                corpse: None,
                category: None,
                recipient: None,
                recipient_id: None,
                fallback_to_main: false,
                filter_mode: Some(loot::QuickLootFilterMode::Skip),
                filter_definition_ref: Some(42),
            })
            .map_err(fault)?;
            assert_eq!(last, expected);

            // Escape closes the menu first, then the window.
            played.client.option_press("the drop", drop_tile)?;
            played.wait("the menu", |app| text(app, add_again).is_some())?;
            for _ in 0..2 {
                assert!(drop_tile(&mut played.client.app).is_some());
                for state in [ButtonState::Pressed, ButtonState::Released] {
                    played.client.key(KeyCode::Escape, Key::Escape, state)?;
                }
                played.wait("no menu", |app| text(app, add_again).is_none())?;
            }
            played.wait("the closed window", |app| search(app).is_none())?;
        }
        Ok(())
    })
}

#[test]
fn a_click_on_a_tracked_creature_opens_its_page() -> TestResult {
    use crate::bevy_shell::game_ui::cyclopedia_tracker::window_cases::row;
    use oteryn_client_runtime::cyclopedia_tracker::{
        CAPABILITY_CYCLOPEDIA_TRACKER_V1, COMMAND_TYPE_BESTIARY_TRACKER, TrackerEntry,
        TrackerSnapshot, encode_snapshot,
    };
    scenario(|| {
        for size in SIZES {
            let book = many()?;
            let capabilities = [&CAPABILITIES[..], &[CAPABILITY_CYCLOPEDIA_TRACKER_V1]].concat();
            let mut played = Played::new(size, &capabilities, &[], move |kind, payload| {
                if kind != COMMAND_TYPE_BESTIARY_TRACKER {
                    return serve(&book, kind, payload);
                }
                encode_snapshot(&TrackerSnapshot {
                    boss: false,
                    entries: vec![TrackerEntry {
                        creature_key: "oteryn:creature.frog".into(),
                        kill_count: 12,
                        thresholds: [10, 20, 30],
                        completed: false,
                    }],
                })
                .map(Answer::accept)
                .ok_or_else(|| fault("tracker"))
            })?;
            played.open("bestiary_tracker")?;
            let frog = |app: &mut App| row(app, false, "Frog");
            played.client.scroll_sidebar_to("the frog", frog)?;
            played.client.click("the frog", frog)?;
            played.wait("the frog's page", |app| {
                line(app, "Health:") && line(app, "20")
            })?;
            assert_eq!(opened(&played), 1);
        }
        Ok(())
    })
}

#[test]
fn a_completed_creature_opened_in_the_bestiary_can_stand_on_a_podium() -> TestResult {
    use crate::bevy_shell::click_harness::player_keys::button_captioned;
    use oteryn_client_runtime::cyclopedia_tracker::CAPABILITY_CYCLOPEDIA_TRACKER_V1;
    use oteryn_protocol_oteryn::house_podium::CAPABILITY_HOUSE_PODIUM_V1;
    scenario(|| {
        // Thirty kills complete the frog; after twelve the server refuses it on a podium.
        for kills in [30, 12] {
            let mut book = many()?;
            book.killed(kills)?;
            let podium = [
                49,
                CAPABILITY_HOUSE_PODIUM_V1,
                CAPABILITY_CYCLOPEDIA_TRACKER_V1,
            ];
            let capabilities = [&CAPABILITIES[..], &podium].concat();
            let mut played = Played::new(SIZES[0], &capabilities, &[], move |kind, payload| {
                if kind == 84 && payload.starts_with(&[255, 4]) {
                    // The loot comes without the identity of its creature, as from the server.
                    let request = quick::decode_request(payload).map_err(fault)?;
                    let mut catalogue = book.page(request);
                    for card in &mut catalogue.cards {
                        card.tracker_key = None;
                    }
                    let references = vec![NonZeroU32::new(42), None, None];
                    let page = quick::Page {
                        catalogue,
                        references,
                    };
                    return page.encode().map(Answer::accept).map_err(fault);
                }
                serve(&book, kind, payload)
            })?;
            open_bestiary(&mut played)?;
            played.wait("the whole list", |app| line(app, "Total: 16"))?;
            press(&mut played, &Act::Category("Amphibic".into()))?;
            press(&mut played, &Act::Creature(9))?;
            played.wait("the frog's page", |app| {
                line(app, "Health:") && line(app, "20")
            })?;
            played.client.click("Close", close)?;
            played.wait("the closed window", |app| search(app).is_none())?;
            played.client.press_chord("Ctrl+Alt+P")?;
            let creature = |app: &mut App| button_captioned(app, "Creature");
            played.client.option_press("Creature", creature)?;
            if kills == 30 {
                played.wait("the frog to choose", |app| text(app, "Frog").is_some())?;
            } else {
                let hint = "Open the Bosstiary, or a creature in the Bestiary, to choose it here";
                played.wait("no creature", |app| text(app, hint).is_some())?;
                assert!(text(&mut played.client.app, "Frog").is_none());
            }
        }
        Ok(())
    })
}

#[test]
fn the_classes_and_the_charms_have_the_sizes_of_the_original() -> TestResult {
    use crate::bevy_shell::game_ui::market::tests::window_sizes::{
        SCREENS, measures, place, texts_fit,
    };
    scenario(|| {
        for size in SCREENS {
            let mut played = open(size, false)?;
            played.wait("the counts of the class", |app| line(app, "Total: 16"))?;
            played.wait("the first class", |app| place(app, "bestiary.card").is_ok())?;
            let app = &mut played.client.app;
            measures(app, "bestiary.grid", [668., 390.])?;
            measures(app, "bestiary.card", [127., 120.])?;
            measures(app, "bestiary.paging", [668., 20.])?;
            let body = place(app, "cyclopedia.body")?;
            let grid = place(app, "bestiary.grid")?;
            let paging = place(app, "bestiary.paging")?;
            assert!((grid.min - body.min).abs().max_element() <= 1., "{grid:?}");
            assert!((paging.min.y - grid.max.y - 5.).abs() <= 1., "{paging:?}");
            for part in ["bestiary.card", "bestiary.paging"] {
                texts_fit(app, part)?;
            }
            let charms = |app: &mut App| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &SubjectButton)>()
                    .iter(world)
                    .find_map(|(entity, button)| {
                        (button.to == Destination::Open(Subject::Charms)).then_some(entity)
                    })
            };
            played.client.click("Charms", charms)?;
            played.wait("the charms", |app| place(app, "charms.lower").is_ok())?;
            let app = &mut played.client.app;
            measures(app, "charms.info", [550., 120.])?;
            measures(app, "charms.reset", [113., 120.])?;
            let info = place(app, "charms.info")?;
            let lower = place(app, "charms.lower")?;
            assert!((lower.width() - 668.).abs() <= 1., "{lower:?}");
            assert!((lower.min.y - info.max.y - 5.).abs() <= 1., "{lower:?}");
            texts_fit(app, "charms.reset")?;
        }
        Ok(())
    })
}
