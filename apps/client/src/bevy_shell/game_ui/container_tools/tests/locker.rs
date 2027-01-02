//! The depot search over the whole client: pictures, the name filter, the places of the picked
//! item and the retrieval.
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, options_page::named, scenario},
        game_ui::market::tests::window_sizes::texts_fit,
    },
    combat_input::PlayCommand,
};
use bevy::{prelude::*, ui::InteractionDisabled};
use oteryn_client_runtime::{
    cui3::depot_search::{
        DepotBox, ItemLocation, MAX_RESULTS, Outcome, Reply, Request, SearchResult, TierCount,
        decode_request, encode_reply,
    },
    server_mechanic::{CommandStatus, ServerMechanicResponse},
};

const COIN: u32 = 3031;
const SWORD: u32 = 3264;

fn stored(client_id: u32, depot: u32) -> SearchResult {
    SearchResult {
        client_id,
        depot,
        stash: 0,
        inbox: 0,
        tiers: vec![TierCount {
            tier: 0,
            count: depot,
        }],
        locations: Vec::new(),
        locations_truncated: false,
    }
}

/// The next depot search request of the client; other windows may ask for names between.
fn asked(client: &mut Client) -> TestResult<Request> {
    let payload = client.command("the depot search", |command| match command {
        PlayCommand::ServerMechanic(command) if command.command_type == 182 => {
            Some(command.payload)
        }
        _ => None,
    })?;
    decode_request(&payload).map_err(|error| format!("{error:?}").into())
}

fn reply(client: &Client, outcome: Outcome, results: Vec<SearchResult>) -> TestResult {
    let payload = encode_reply(&Reply {
        outcome,
        retrieved: u32::from(outcome == Outcome::Retrieved),
        results,
    })
    .map_err(|error| format!("{error:?}"))?;
    answer(client, CommandStatus::Accepted, payload);
    Ok(())
}

fn answer(client: &Client, status: CommandStatus, payload: Vec<u8>) {
    client
        .outbox
        .bevy_depot_search_result(&ServerMechanicResponse {
            command_id: 1,
            status,
            server_sequence: 1,
            payload,
        });
}

fn tile(app: &mut App, item: u32) -> Option<Entity> {
    let start = format!("Item {item} × ");
    let world = app.world_mut();
    world
        .query::<(Entity, &Name)>()
        .iter(world)
        .find_map(|(entity, name)| name.as_str().starts_with(&start).then_some(entity))
}

/// The enabled button of the window with this caption.
fn button(app: &mut App, caption: &str) -> Option<Entity> {
    let mut open = vec![named(app, "locker_search.panel")?];
    let world = app.world();
    while let Some(entity) = open.pop() {
        for child in world.get::<Children>(entity).into_iter().flatten() {
            if world
                .get::<Text>(*child)
                .is_some_and(|text| text.0 == caption)
            {
                return (world.get::<InteractionDisabled>(entity).is_none()).then_some(entity);
            }
            open.push(*child);
        }
    }
    None
}

fn reads(app: &mut App, wanted: &str) -> bool {
    let world = app.world_mut();
    world
        .query::<&Text>()
        .iter(world)
        .any(|text| text.0.contains(wanted))
}

fn open(size: [u32; 2]) -> TestResult<Client> {
    let mut client = Client::new(size, |_, outbox| {
        outbox.bevy_depot_search_initialize();
        Ok(())
    })?;
    client.press_own_key("0153-depot-search-open")?;
    assert_eq!(asked(&mut client)?, Request::Open { after: 0 });
    // A full page leads on to the next one.
    let page: Vec<_> = (COIN..)
        .take(MAX_RESULTS)
        .map(|item| stored(item, 7))
        .collect();
    let after = COIN + 63;
    reply(&client, Outcome::More, page)?;
    assert_eq!(asked(&mut client)?, Request::Open { after });
    reply(&client, Outcome::Listed, vec![stored(SWORD, 1)])?;
    client.wait("both items", |app| {
        tile(app, COIN).is_some() && tile(app, SWORD).is_some()
    })?;
    Ok(client)
}

#[test]
fn a_picked_item_shows_its_places_and_comes_to_the_player() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = open(size)?;
            client.click("the coins", |app| tile(app, COIN))?;
            assert_eq!(asked(&mut client)?, Request::Search { client_id: COIN });
            reply(&client, Outcome::Found, vec![stored(COIN, 7)])?;
            let places = Request::Detail {
                client_id: COIN,
                tier: 0,
            };
            assert_eq!(asked(&mut client)?, places);
            let mut found = stored(COIN, 7);
            let depot_box = Some(DepotBox {
                town_id: 8,
                box_number: 3,
            });
            found.locations = [3, 4]
                .map(|quantity| ItemLocation {
                    depot_box,
                    path: vec![u64::from(quantity)],
                    quantity,
                })
                .into();
            reply(&client, Outcome::Detailed, vec![found])?;
            client.wait("the places", |app| {
                reads(app, "Depot: 7") && reads(app, "Depot town 8, box 3: 7")
            })?;
            texts_fit(&mut client.app, "locker_search.panel")?;

            client.click("Retrieve all", |app| button(app, "Retrieve all"))?;
            assert_eq!(
                asked(&mut client)?,
                Request::Retrieve {
                    client_id: COIN,
                    all: true
                }
            );
            reply(&client, Outcome::Retrieved, Vec::new())?;
            assert_eq!(asked(&mut client)?, Request::Search { client_id: COIN });
            reply(&client, Outcome::NotFound, Vec::new())?;
            assert_eq!(asked(&mut client)?, Request::Open { after: 0 });
            reply(&client, Outcome::Listed, vec![stored(SWORD, 1)])?;
            client.wait("the coins are gone", |app| {
                reads(app, "No longer stored") && button(app, "Retrieve all").is_none()
            })?;

            client.click("Close", |app| button(app, "Close"))?;
            client.wait("the closed window", |app| {
                named(app, "locker_search.panel").is_none()
            })?;
        }
        Ok(())
    })
}

#[test]
fn the_search_field_leaves_the_matching_items_and_keeps_its_text() -> TestResult {
    scenario(|| {
        let mut client = open(SIZES[0])?;
        let text = SWORD.to_string();
        let field = |app: &mut App| named(app, "locker_search.field");
        client.option_type("the search field", field, &text)?;
        client.wait("the sword alone", |app| {
            tile(app, SWORD).is_some() && tile(app, COIN).is_none()
        })?;
        client.click("the sword", |app| tile(app, SWORD))?;
        assert_eq!(asked(&mut client)?, Request::Search { client_id: SWORD });
        answer(&client, CommandStatus::Rejected, Vec::new());
        client.wait("the refusal", |app| {
            reads(app, "The server refused the depot search.")
        })?;
        let field = field(&mut client.app).ok_or("field")?;
        let typed = (client.app.world().get::<bevy::text::EditableText>(field))
            .ok_or("text")?
            .value()
            .to_string();
        assert_eq!(typed, text);
        Ok(())
    })
}
