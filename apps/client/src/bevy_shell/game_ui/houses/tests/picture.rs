//! The picture of the chosen house and the reason of a grey Bid button.
use super::*;
use crate::bevy_shell::game_ui::{
    cyclopedia_map::terrain::Cache,
    live_client_tests::batch17_script::{Answer, Played},
    parts::HoverText,
};
use bevy::ui_widgets::Button;
use ground::Picture;
use oteryn_protocol_oteryn::premium_overview::{OPERATION, Overview, State};

/// Character info; its operation 5 is the Premium overview.
const CHARACTER_INFO: (u32, u32) = (97, 113);

fn turn(live: &mut Live, name: &str) -> TestResult {
    let name = format!("cyclopedia.houses.{name}");
    live.client.option_press(&name, |app| named(app, &name))
}
/// Waits for the picture of this place.
fn pictured(live: &mut Live, centre: (i32, i32), floor: i8, zoom: i8) -> TestResult {
    live.client.wait("the picture of the house", |app| {
        let sight = app.world().resource::<Picture>().painted();
        sight.is_some_and(|sight| (sight.centre, sight.floor, sight.zoom) == (centre, floor, zoom))
    })
}
/// The middle of the chosen entrance and of the picture's frame.
fn middles(app: &mut App, name: &str) -> Option<[Vec2; 2]> {
    let places = [
        format!("cyclopedia.houses.entrance.{name}"),
        "cyclopedia.houses.map".into(),
    ]
    .map(|name| {
        let entity = named(app, &name)?;
        let place = app.world().get::<bevy::ui::UiGlobalTransform>(entity)?;
        Some(place.translation)
    });
    Some([places[0]?, places[1]?])
}

/// `house.otui`: the picture shows the place of the house, and its buttons change floor and zoom.
#[test]
fn the_picture_of_a_house_turns_its_floors_and_zooms() -> TestResult {
    scenario(|| {
        let mut live = opened(SIZES[0], Vec::new())?;
        live.client.app.world_mut().resource_mut::<Cache>().root =
            Some(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        pick(&mut live, TOWNS, "Thais")?;
        town(&mut live, &[auction(TOWER), auction(VILLAGE_1)])?;
        choose(&mut live, "Fibula Village 1")?;
        let village = (32_176, 32_433);
        pictured(&mut live, village, 7, 2)?;
        live.client.wait("the house in the middle", |app| {
            middles(app, "Fibula Village 1").is_some_and(|[dot, frame]| dot.distance(frame) < 8.)
        })?;

        turn(&mut live, "zoom.in")?;
        pictured(&mut live, village, 7, 3)?;
        turn(&mut live, "zoom.out")?;
        turn(&mut live, "zoom.out")?;
        pictured(&mut live, village, 7, 1)?;
        turn(&mut live, "floor.up")?;
        pictured(&mut live, village, 6, 1)?;
        // The entrance is not on that floor.
        live.client.wait("no entrance", |app| {
            named(app, "cyclopedia.houses.entrance.Fibula Village 1").is_some_and(|dot| {
                let shown = app.world().get::<InheritedVisibility>(dot);
                let size = app.world().get::<ComputedNode>(dot);
                shown.is_none_or(|shown| !shown.get())
                    || size.is_none_or(|size| size.size() == Vec2::ZERO)
            })
        })?;
        turn(&mut live, "floor.down")?;
        pictured(&mut live, village, 7, 1)?;

        // Another house is shown from its own floor again.
        choose(&mut live, "Demon Tower")?;
        pictured(&mut live, (32_601, 32_116), 7, 2)
    })
}

/// The Bid button with its hint and whether it is grey.
fn bid_button(app: &mut App) -> Option<(String, bool)> {
    let button = act(app, Act::Bid)?;
    let world = app.world();
    world.get::<Button>(button)?;
    Some((
        world
            .get::<HoverText>(button)
            .map_or_else(String::new, |hint| hint.0.clone()),
        world.get::<InteractionDisabled>(button).is_some(),
    ))
}

/// `house_bid` takes no bid on a house from an account without Premium time; the button says so
/// before the player tries.
#[test]
fn without_premium_time_the_bid_button_is_grey_and_says_why() -> TestResult {
    scenario(|| {
        for (state, left, wanted) in [
            (State::None, None, ("You need a premium account.", true)),
            (State::Active, Some(HOUR * 1_000), ("", false)),
        ] {
            let overview = Overview {
                state,
                authority_revision: 1,
                observed_at_us: NOW * 1_000,
                expires_at_us: left.map(|left| NOW * 1_000 + left),
                valid_for_us: 0,
                features: Vec::new(),
            };
            let premium = overview.encode().ok_or("premium state")?;
            let houses = encode_house_page(&[auction(VILLAGE_1)], None, true)
                .map_err(|error| format!("{error:?}"))?;
            let own = encode_reply(&HouseSaleReply {
                now_unix_ms: NOW,
                rows: Vec::new(),
                has_more: false,
            })
            .map_err(|error| format!("{error:?}"))?;
            let script = move |kind: u32, payload: &[u8]| {
                let answer = if kind == CHARACTER_INFO.1 && payload == [OPERATION] {
                    &premium
                } else if kind == COMMAND_TYPE_HOUSE_QUERY {
                    &houses
                } else if kind == COMMAND {
                    &own
                } else {
                    return Ok::<_, String>(Answer::reject(Vec::new()));
                };
                Ok(Answer::accept(answer.clone()))
            };
            let mut capabilities = CAPABILITIES.to_vec();
            capabilities.push(CHARACTER_INFO.0);
            let mut played = Played::new(SIZES[0], &capabilities, &[], script)?;
            let client = &mut played.client;
            client.wait("the houses of the session", |app| {
                Live::play(app).is_some_and(|play| play.link.house_panel().model.selected)
            })?;
            client.link()?.house_world(WORLD_TEXT);
            client
                .app
                .world_mut()
                .non_send_mut::<HostOwner>()
                .request_toolbar_house();
            client.wait("the tab", |app| window(app).is_some())?;
            let town = rows::TOWNS
                .iter()
                .position(|town| town.0 == "Thais")
                .ok_or("Thais")?;
            {
                let mut state = client.app.world_mut().resource_mut::<HouseWindow>();
                state.filter.town = town + 1;
                state.query = true;
            }
            client.wait("the Bid button", |app| {
                bid_button(app).is_some_and(|(hint, grey)| (hint.as_str(), grey) == wanted)
            })?;
        }
        Ok(())
    })
}
