//! The Character tab driven by the player's pointer and keys on a real session.
use super::{cyclopedia::Group, *};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, options_page::named, scenario},
    game_ui::{
        cyclopedia_frame,
        live_client_tests::{
            Live,
            batch33_window::{button_in, texts_in},
        },
        projection::ItemArtwork,
    },
};
use oteryn_client_runtime::cyclopedia_character::{
    EquippedItem,
    items::{Location, Page, Row, filtered},
    profile::Profile,
};

const WINDOW: &str = "cyclopedia.window";
const PAGE: &str = "cyclopedia.page";
/// `cyclopedia_character_wire` of the progression dispatch.
const READ: u32 = 388;
const SWORD: &str = "oteryn:item.tibia.i3288";
const SHIELD: &str = "oteryn:item.tibia.i3412";

/// The summary holds a sword in the inventory and shields in the stash.
fn holdings(query: &filtered::Query) -> Option<Vec<u8>> {
    let items = [
        (SWORD, "magic sword", [1, 0, 0, 0]),
        (SHIELD, "wooden shield", [0, 0, 1234, 0]),
    ];
    let (rows, names): (Vec<_>, Vec<_>) = items
        .into_iter()
        .filter(|(_, name, quantities)| {
            name.contains(&query.search)
                && query
                    .location
                    .is_none_or(|place| quantities[place as usize] > 0)
        })
        .map(|(definition, name, quantities)| {
            let row = Row {
                definition: definition.into(),
                quantities,
            };
            (row, name.to_owned())
        })
        .unzip();
    filtered::Page {
        holdings: Page {
            offset: 0,
            total: u16::try_from(rows.len()).ok()?,
            rows,
        },
        names,
    }
    .encode()
    .ok()
}

fn answer(kind: u32, payload: &[u8]) -> Option<Vec<u8>> {
    if kind != READ {
        return None;
    }
    if let Ok(query) = filtered::Query::decode(payload) {
        return holdings(&query);
    }
    match payload.first()? {
        1 => TabView::GeneralStats(GeneralStats {
            level: 42,
            experience: 987_654,
            magic_level: 9,
            skills: [11, 12, 13, 14, 15, 16, 17],
            stamina_minutes: 125,
            offline_training_minutes: 60,
            last_vitals: Some((444, 222)),
        })
        .encode()
        .ok(),
        2 => TabView::RecentDeaths(vec![(
            1_700_000_000_123,
            "Died at Level 41 by Dragon".into(),
        )])
        .encode()
        .ok(),
        132 => Profile {
            character: [7; 16],
            name: "Explorer".into(),
            badges: Vec::new(),
            equipment: vec![EquippedItem {
                slot: 5,
                definition: SHIELD.into(),
                quantity: 1,
            }],
        }
        .encode()
        .ok(),
        _ => None,
    }
}

fn control(app: &mut App, kind: Kind) -> Option<Entity> {
    app.world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| (control.kind == kind).then_some(entity))
}

/// Whether the player sees the line of this category.
fn seen(app: &mut App, tab: Tab) -> bool {
    control(app, Kind::Tab(tab)).is_some_and(|line| {
        app.world()
            .get::<ComputedNode>(line)
            .is_some_and(|node| node.size().cmpgt(Vec2::ZERO).all())
    })
}

fn pictures(app: &mut App) -> Vec<u16> {
    app.world_mut()
        .query::<&ItemArtwork>()
        .iter(app.world())
        .map(|art| art.key.0)
        .collect()
}

fn close(app: &mut App) -> Option<Entity> {
    app.world_mut()
        .query_filtered::<Entity, With<cyclopedia_frame::Close>>()
        .iter(app.world())
        .next()
}

#[test]
fn groups_open_one_at_a_time_and_the_header_shows_the_equipment() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = Live::new(size, &[6, 199, filtered::CAPABILITY], &[])?.answered(answer);
            live.client.press_chord("Ctrl+U")?;
            live.until("the experience", |app| {
                texts_in(app, PAGE).contains("987,654")
            })?;
            let deaths = Tab::Character(CharacterTab::RecentDeaths);
            let offence = Tab::Character(CharacterTab::Offence);
            assert!(seen(&mut live.client.app, offence));
            assert!(!seen(&mut live.client.app, deaths));

            live.client.option_press("Battle Results", |app| {
                button_in(app, WINDOW, "Battle Results")
            })?;
            live.until("the battle group", |app| seen(app, deaths))?;
            assert!(!seen(&mut live.client.app, offence));
            // A group is only a heading; the page stays.
            assert!(texts_in(&mut live.client.app, PAGE).contains("987,654"));
            live.client
                .option_press("Recent Deaths", |app| control(app, Kind::Tab(deaths)))?;
            live.until("the death", |app| {
                let page = texts_in(app, PAGE);
                page.contains("2023-11-14 22:13:20 UTC")
                    && page.contains("Died at Level 41 by Dragon")
            })?;
            live.client.option_press("Battle Results", |app| {
                control(app, Kind::Group(Group::Battle))
            })?;
            live.until("the closed group", |app| !seen(app, deaths))?;

            live.client
                .option_press("the header", |app| named(app, "cyclopedia.header"))?;
            live.until("the profile", |app| {
                texts_in(app, PAGE).contains("You are inspecting: Explorer")
            })?;
            assert!(pictures(&mut live.client.app).contains(&3412));
            live.client
                .option_press("the outfit", |app| control(app, Kind::Outfit))?;
            live.until("the outfit", |app| {
                named(app, "cyclopedia.outfit").is_some()
                    && named(app, "cyclopedia.equipment").is_none()
            })?;
            live.client
                .option_press("the equipment", |app| control(app, Kind::Outfit))?;
            live.until("the equipment", |app| {
                named(app, "cyclopedia.equipment").is_some()
            })?;

            live.client.option_press("Close", close)?;
            live.until("the closed window", |app| named(app, WINDOW).is_none())?;
        }
        Ok(())
    })
}

#[test]
fn the_item_summary_follows_typing_and_adds_up_the_checked_places() -> TestResult {
    fn searched(app: &App) -> Option<String> {
        let play = Live::play(app)?;
        Some(play.link.cyclopedia_character_panel().items.search)
    }
    fn last(live: &[Vec<u8>]) -> TestResult<(String, Option<Location>)> {
        let query = live
            .iter()
            .filter_map(|payload| filtered::Query::decode(payload).ok())
            .next_back()
            .ok_or("no summary read")?;
        Ok((query.search, query.location))
    }
    scenario(|| {
        for size in SIZES {
            let mut live = Live::new(size, &[6, 199, filtered::CAPABILITY], &[])?.answered(answer);
            live.client.press_chord("Ctrl+U")?;
            live.until("the experience", |app| {
                texts_in(app, PAGE).contains("987,654")
            })?;
            live.client
                .option_press("Item Summary", |app| button_in(app, WINDOW, "Item Summary"))?;
            // The summary opens with the inventory alone.
            live.until("the sword", |app| {
                texts_in(app, PAGE).contains("magic sword")
            })?;
            assert_eq!(
                last(&live.sent(READ))?,
                (String::new(), Some(Location::Inventory))
            );
            assert!(!texts_in(&mut live.client.app, PAGE).contains("wooden shield"));
            assert!(pictures(&mut live.client.app).contains(&3288));

            live.client.option_press("Supply Stash", |app| {
                control(app, Kind::HoldingsLocation(Location::Stash))
            })?;
            live.until("the shields", |app| {
                let page = texts_in(app, PAGE);
                page.contains("wooden shield")
                    && page.contains("1,234")
                    && page.contains("magic sword")
            })?;
            assert_eq!(last(&live.sent(READ))?, (String::new(), None));

            // No button: the rows follow the typing.
            live.client.option_type(
                "the search",
                |app| {
                    app.world_mut()
                        .query_filtered::<Entity, With<cyclopedia::HoldingsSearch>>()
                        .iter(app.world())
                        .next()
                },
                "shield",
            )?;
            live.until("the found shields", |app| {
                let page = texts_in(app, PAGE);
                searched(app).as_deref() == Some("shield")
                    && page.contains("wooden shield")
                    && !page.contains("magic sword")
            })?;
            assert_eq!(last(&live.sent(READ))?, ("shield".into(), None));

            live.client
                .option_press("Show as Grid", |app| button_in(app, WINDOW, "Show as Grid"))?;
            live.until("the grid", |app| {
                named(app, "cyclopedia.holdings").is_some() && pictures(app).contains(&3412)
            })?;
            assert!(!texts_in(&mut live.client.app, PAGE).contains("wooden shield"));
            live.client
                .option_press("Show as List", |app| button_in(app, WINDOW, "Show as List"))?;
            live.until("the list", |app| {
                texts_in(app, PAGE).contains("wooden shield")
            })?;

            // Without the stash the inventory holds no shield.
            live.client.option_press("Supply Stash", |app| {
                control(app, Kind::HoldingsLocation(Location::Stash))
            })?;
            live.until("no rows", |app| {
                texts_in(app, PAGE).contains("No confirmed rows")
            })?;
            assert_eq!(
                last(&live.sent(READ))?,
                ("shield".into(), Some(Location::Inventory))
            );
            live.client.option_press("Close", close)?;
            live.until("the closed window", |app| named(app, WINDOW).is_none())?;
        }
        Ok(())
    })
}
