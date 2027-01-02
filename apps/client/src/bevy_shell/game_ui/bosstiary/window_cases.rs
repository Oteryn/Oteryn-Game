//! The Bosstiary page by mouse and keyboard, in the whole client.
use super::*;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played},
};
use oteryn_client_runtime::boss_encounter::{
    CAPABILITY_BOSS_ENCOUNTER_V1,
    catalogue::{Entry, Page},
};
use oteryn_client_ui::localization::{Language, with_language};

/// Nine bosses with kills, "Boss 1" to "Boss 9", and one that was never killed.
fn catalogue() -> Result<Answer, String> {
    Page {
        next: None,
        points: 20,
        entries: (0..10)
            .map(|id| Entry {
                key: format!("oteryn:creature.boss_{id}"),
                name: format!("Boss {id}"),
                category: if id == 4 { 3 } else { 1 },
                kills: id * 3,
                thresholds: [5, 10, 20],
                points: [10, 30, 60],
                look: 1,
                object: false,
            })
            .collect(),
    }
    .encode()
    .map(Answer::accept)
    .ok_or_else(|| "catalogue".into())
}

/// The bosses of the open page.
fn cards(app: &App) -> Vec<String> {
    match &app.world().resource::<State>().model {
        Some(Model::Gallery(gallery)) => (gallery.cards.iter())
            .map(|card| card.boss.name.clone())
            .collect(),
        _ => Vec::new(),
    }
}

fn shows(client: &mut Client, what: &str, ids: &[u32]) -> TestResult {
    let wanted: Vec<String> = ids.iter().map(|id| format!("Boss {id}")).collect();
    client.wait(what, |app| cards(app) == wanted)
}

fn with<C: Component>(app: &mut App, wanted: impl Fn(&C) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &C)>()
        .iter(world)
        .find_map(|(entity, component)| wanted(component).then_some(entity))
}

fn arrow(app: &mut App, forward: bool) -> Option<Entity> {
    with::<Action>(app, |action| action.kind == Kind::Page { forward })
}

#[test]
fn the_player_turns_the_pages_filters_and_searches_the_bosses() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = Played::new(
                size,
                &[CAPABILITY_BOSS_ENCOUNTER_V1],
                &[],
                |kind, payload| match kind {
                    133 if payload.starts_with(b"BCT1") => catalogue(),
                    _ => Ok(Answer::reject(Vec::new())),
                },
            )?;
            played.open("bosstiary")?;
            let client = &mut played.client;
            shows(client, "the first page", &[1, 2, 3, 4, 5, 6, 7, 8])?;
            client.click("the right arrow", |app| arrow(app, true))?;
            // A boss without a kill comes last and has no name on its card.
            shows(client, "the second page", &[9, 0])?;
            played.reads("2 / 2")?;
            let client = &mut played.client;
            let names = window_text(&mut client.app);
            assert!(names.contains("Boss 9") && !names.contains("Boss 0"));
            client.click("the left arrow", |app| arrow(app, false))?;
            shows(client, "the first page again", &[1, 2, 3, 4, 5, 6, 7, 8])?;

            let nemesis = |filter: &Filter| *filter == Filter::Type(2);
            client.click("Nemesis", |app| with(app, nemesis))?;
            shows(client, "no Nemesis", &[1, 2, 3, 5, 6, 7, 8, 9])?;
            client.click("Nemesis", |app| with(app, nemesis))?;
            let few = |filter: &Filter| *filter == Filter::Stage(1);
            client.click("Few Kills", |app| with(app, few))?;
            shows(
                client,
                "no boss below its first goal",
                &[2, 3, 4, 5, 6, 7, 8, 9],
            )?;
            client.click("Few Kills", |app| with(app, few))?;
            shows(client, "every boss", &[1, 2, 3, 4, 5, 6, 7, 8])?;

            let search = |app: &mut App| with::<controls::BossSearch>(app, |_| true);
            client.option_type("the search", search, "boss 9")?;
            shows(client, "the found boss", &[9])?;
            client.option_type("the search", search, "boss 0")?;
            shows(client, "a boss without a kill is not found", &[])?;
            client.click("the cross of the search", |app| {
                with::<Name>(app, |name| name.as_str() == "Clear the search")
            })?;
            shows(client, "every boss again", &[1, 2, 3, 4, 5, 6, 7, 8])?;
            client.click("Close", |app| {
                with::<cyclopedia_frame::Close>(app, |_| true)
            })?;
            client.wait("the closed window", |app| {
                with::<Shell>(app, |_| true).is_none()
            })?;
        }
        Ok(())
    })
}

#[test]
fn the_catalogue_has_the_sizes_of_the_original() -> TestResult {
    use crate::bevy_shell::game_ui::live_client_tests::layout::place as corner;
    use crate::bevy_shell::game_ui::market::tests::window_sizes::{
        SCREENS, measures, place, texts_fit,
    };
    scenario(|| {
        for size in SCREENS {
            for language in [Language::En, Language::Pl] {
                with_language(language, || -> TestResult {
                    let mut played = Played::new(
                        size,
                        &[CAPABILITY_BOSS_ENCOUNTER_V1],
                        &[],
                        |kind, payload| match kind {
                            133 if payload.starts_with(b"BCT1") => catalogue(),
                            _ => Ok(Answer::reject(Vec::new())),
                        },
                    )?;
                    played.open("bosstiary")?;
                    shows(
                        &mut played.client,
                        "the first page",
                        &[1, 2, 3, 4, 5, 6, 7, 8],
                    )?;
                    let app = &mut played.client.app;
                    measures(app, "bosstiary.filter", [499., 68.])?;
                    measures(app, "bosstiary.cards", [668., 317.])?;
                    measures(app, "bosstiary.card", [159., 151.])?;
                    let filter = place(app, "bosstiary.filter")?;
                    let cards = place(app, "bosstiary.cards")?;
                    // The first card of the page, whichever of them the world lists first.
                    let world = app.world_mut();
                    let found: Vec<Entity> = world
                        .query::<(Entity, &Name)>()
                        .iter(world)
                        .filter_map(|(entity, name)| {
                            (name.as_str() == "bosstiary.card").then_some(entity)
                        })
                        .collect();
                    let card = found
                        .into_iter()
                        .filter_map(|card| corner(world, card))
                        .reduce(|first, card| {
                            let key = |place: &Rect| place.min.y * 10_000. + place.min.x;
                            if key(&card) < key(&first) {
                                card
                            } else {
                                first
                            }
                        })
                        .ok_or("a card")?;
                    assert!((cards.min.y - filter.max.y - 5.).abs() <= 1., "{cards:?}");
                    assert!(
                        (card.min - cards.min - 5.).abs().max_element() <= 1.,
                        "{card:?}"
                    );
                    for part in ["bosstiary.filter", "bosstiary.cards", "bosstiary.legend"] {
                        texts_fit(app, part)?;
                    }

                    Ok(())
                })?;
            }
        }
        Ok(())
    })
}
