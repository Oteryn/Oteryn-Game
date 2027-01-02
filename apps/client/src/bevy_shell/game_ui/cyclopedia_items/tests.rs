//! The Items tab driven by the player's pointer and keys, against a scripted server.
use super::*;
use crate::{
    bevy_shell::{
        click_harness::{
            Client, SIZES, TestResult, options_page::named, player_keys::button_captioned, scenario,
        },
        game_ui::{
            GameModal,
            cyclopedia_frame::tests::{go, open},
            cyclopedia_navigation::Subject,
            parts::{Cell, Combo},
        },
    },
    combat_input::PlayCommand,
};
use bevy::{
    time::TimeUpdateStrategy,
    ui::{Checked, InteractionDisabled},
};
use oteryn_client_runtime::{
    market::market_details,
    server_mechanic::{CommandStatus, ServerMechanicResponse},
};
use oteryn_client_ui::{
    inspection as wire,
    market::details::{Query as MarketQuery, Reply as MarketReply, Statistics},
};
use std::time::Duration;

const ARMOR: u32 = 11;
const SWORD: u32 = 42;
const SEARCH: &str = "cyclopedia.items.search";
const OWN: &str = "cyclopedia.items.own";
const RESULT: &str = "cyclopedia.items.result";
const NOTICE: &str = "cyclopedia.items.notice";
const DETAILS: &str = "cyclopedia.items.details";
const TRACK: &str = "Track drops of this item";

fn visible(app: &mut App) -> String {
    let world = app.world_mut();
    world
        .query::<(&Text, &InheritedVisibility)>()
        .iter(world)
        .filter(|(_, shown)| shown.get())
        .map(|(text, _)| text.0.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}
fn reads(app: &mut App, name: &str) -> String {
    named(app, name)
        .and_then(|entity| app.world().get::<Text>(entity))
        .map(|text| text.0.clone())
        .unwrap_or_default()
}
/// The row of a list that carries the text.
fn row(app: &mut App, text: &str) -> Option<Entity> {
    let world = app.world_mut();
    let found: Vec<Entity> = world
        .query::<(&Text, &ChildOf)>()
        .iter(world)
        .filter(|(found, _)| found.0 == text)
        .map(|(_, parent)| parent.parent())
        .collect();
    found.into_iter().find(|parent| {
        world
            .get::<Cell>(*parent)
            .is_some_and(|cell| cell.index().is_some())
    })
}
/// The check box with the caption.
fn box_of(app: &mut App, caption: &str) -> Option<Entity> {
    let world = app.world_mut();
    let found: Vec<Entity> = world
        .query::<(&Text, &ChildOf)>()
        .iter(world)
        .filter(|(found, _)| found.0 == caption)
        .map(|(_, parent)| parent.parent())
        .collect();
    found
        .into_iter()
        .find(|parent| world.get::<Check>(*parent).is_some())
}
fn is_checked(app: &mut App, caption: &str) -> bool {
    box_of(app, caption).is_some_and(|entity| app.world().get::<Checked>(entity).is_some())
}

fn item(definition_ref: u32, name: &str, attributes: &[(&str, &str)]) -> wire::InspectedItem {
    wire::InspectedItem {
        slot: 0,
        definition_ref,
        count: 1,
        tier: 0,
        name: name.into(),
        attributes: attributes
            .iter()
            .map(|(key, value)| ((*key).into(), (*value).into()))
            .collect(),
    }
}
fn respond(client: &Client, status: CommandStatus, payload: Vec<u8>) -> TestResult {
    client
        .link()?
        .bevy_item_details_response(&ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status,
            payload,
        });
    Ok(())
}
fn reply(client: &Client, items: Vec<wire::InspectedItem>) -> TestResult {
    let payload = wire::encode_reply(&wire::Reply {
        status: 1,
        requests: vec![],
        catalogue: None,
        items,
    })
    .map_err(|error| format!("{error:?}"))?;
    respond(client, CommandStatus::Accepted, payload)
}
/// The server names the categories in the first item of a page (`inspection::catalogue::project`).
fn page(client: &Client, mut items: Vec<wire::InspectedItem>) -> TestResult {
    if let Some(first) = items.first_mut() {
        first
            .attributes
            .push(("Catalogue categories".into(), "Armors|Swords".into()));
    }
    reply(client, items)
}
fn the_sword() -> wire::InspectedItem {
    item(SWORD, "Crystal sword", &[("Category", "Swords")])
}
fn the_armor() -> wire::InspectedItem {
    item(ARMOR, "Plate armor", &[("Category", "Armors")])
}
/// Both items by their names, as the server sends them.
fn all_items() -> Vec<wire::InspectedItem> {
    vec![the_sword(), the_armor()]
}

fn request(client: &mut Client, what: &str) -> TestResult<Request> {
    let payload = client.command(what, |command| match command {
        PlayCommand::ServerMechanic(command) if command.capability == 132 => Some(command.payload),
        _ => None,
    })?;
    wire::decode_request(&payload).map_err(|error| format!("{error:?}").into())
}
fn browse(after: u32, category: u8, search: &str) -> TestResult<Request> {
    Ok(Request::CatalogueQuery(
        catalogue::ordered_items(after, category, search, true)
            .map_err(|error| format!("{error:?}"))?,
    ))
}
fn drops(after: u16) -> Request {
    Request::CatalogueQuery(catalogue::Query::Drops {
        reference: SWORD,
        after,
    })
}
/// No inspection command leaves the client in the next frames.
fn silent(client: &mut Client, frames: usize) -> TestResult {
    for _ in 0..frames {
        client.app.update();
        while let Ok(command) = client.commands.try_recv() {
            if let PlayCommand::ServerMechanic(command) = &command
                && command.capability == 132
            {
                return Err(format!("unexpected {command:?}").into());
            }
        }
    }
    Ok(())
}

/// Types a name without a rest between the letters, however slow the frames are.
fn search_for(client: &mut Client, name: &str) -> TestResult {
    client
        .app
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(1)));
    client.option_type("search", |app| named(app, SEARCH), name)?;
    client.app.insert_resource(TimeUpdateStrategy::Automatic);
    Ok(())
}
/// The button of a filter; the skill window has a "Level" of its own.
fn filter(app: &mut App, toggle: Toggle) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Toggle)>()
        .iter(world)
        .find_map(|(entity, found)| (*found == toggle).then_some(entity))
}

/// The game with everything the tab uses.
fn game(size: [u32; 2]) -> TestResult<Client> {
    Client::new(size, |owner, outbox| {
        outbox.bevy_analyser_initialize();
        outbox.bevy_market_initialize(true);
        outbox.bevy_quick_loot_selected(true);
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .bevy_item_details_selected(true);
        Ok(())
    })
}
/// Opens the tab, which shows the server's categories and no list yet.
fn show_tab(client: &mut Client) -> TestResult {
    client.link()?.item_catalogue_open();
    assert_eq!(request(client, "categories")?, browse(0, 0, "")?);
    page(client, all_items())?;
    client.wait("the categories", |app| row(app, "Swords").is_some())?;
    assert!(row(&mut client.app, "Crystal sword").is_none());
    Ok(())
}
fn tab(size: [u32; 2]) -> TestResult<Client> {
    let mut client = game(size)?;
    show_tab(&mut client)?;
    Ok(client)
}
/// The category "Swords" with one sword.
fn swords(size: [u32; 2]) -> TestResult<Client> {
    let mut client = tab(size)?;
    client.click("Swords", |app| row(app, "Swords"))?;
    assert_eq!(request(&mut client, "swords")?, browse(0, 2, "")?);
    page(&client, vec![the_sword()])?;
    client.wait("the sword", |app| row(app, "Crystal sword").is_some())?;
    Ok(client)
}
fn sword_details() -> wire::InspectedItem {
    item(
        SWORD,
        "Crystal sword",
        &[("Category", "Swords"), ("Attack", "35")],
    )
}
/// Chooses the sword and answers its price, details and drop sources.
fn choose_sword(client: &mut Client, average: Option<u64>) -> TestResult {
    client.click("Crystal sword", |app| row(app, "Crystal sword"))?;
    statistics(client, average)?;
    assert_eq!(request(client, "details")?, Request::Catalogue(SWORD));
    reply(client, vec![sword_details()])?;
    assert_eq!(request(client, "drops")?, drops(0));
    reply(client, vec![item(SWORD, "Crystal sword", &[])])?;
    client.wait("the details", |app| visible(app).contains("Attack: 35"))
}
/// Answers the price request; `None` is the server's refusal of too many requests.
fn statistics(client: &mut Client, average: Option<u64>) -> TestResult {
    let command = client.command("statistics", |command| match command {
        PlayCommand::Feature(command)
            if market_details::decode_query(&command.payload)
                .is_ok_and(|query| query == MarketQuery::Statistics { definition: SWORD }) =>
        {
            Some(command)
        }
        _ => None,
    })?;
    let answer = match average {
        None => MarketReply::Refused {
            code: market_details::STATISTICS_RATE_LIMITED,
        },
        // Nobody traded the item: there is no price.
        Some(0) => MarketReply::Statistics(Statistics {
            definition: SWORD,
            as_of_us: 2_592_000_000_000,
            ..default()
        }),
        Some(price) => MarketReply::Statistics(Statistics {
            definition: SWORD,
            as_of_us: 2_592_000_000_000,
            trades: 1,
            units: 1,
            minimum: Some(price),
            maximum: Some(price),
            average: Some(price),
            sell: market_details::PriceSummary {
                trades: 1,
                units: 1,
                minimum: Some(price),
                maximum: Some(price),
                average: Some(price),
            },
            ..default()
        }),
    };
    client.outbox.bevy_market_reply(
        &command,
        &oteryn_session::GatedCommandResult {
            command_id: 2,
            server_sequence: 2,
            status: oteryn_session::CommandStatus::Accepted,
            payload: market_details::encode_reply(&answer).map_err(|error| format!("{error:?}"))?,
        },
    );
    Ok(())
}

#[test]
fn cyclopedia_items_rejects_invalid_search_for_all_filters() -> TestResult {
    scenario(|| {
        let mut client = tab(SIZES[0])?;
        // 33 letters of two bytes are over the 64 bytes of a request.
        search_for(&mut client, &"é".repeat(33))?;
        client.wait("the reason", |app| {
            reads(app, NOTICE) == "Search text is too long"
        })?;
        silent(&mut client, 5)
    })
}

#[test]
fn wire_limit_preserves_catalogue_filters() -> TestResult {
    scenario(|| {
        let mut client = swords(SIZES[0])?;
        let before = client.link()?.inspection_panel();
        search_for(&mut client, &"é".repeat(33))?;
        client.wait("the reason", |app| {
            reads(app, NOTICE) == "Search text is too long"
        })?;
        silent(&mut client, 5)?;
        assert_eq!(client.link()?.inspection_panel(), before);
        assert!(row(&mut client.app, "Crystal sword").is_some());
        Ok(())
    })
}

#[test]
fn trimmed_search_fits_wire_limit() -> TestResult {
    scenario(|| {
        let mut client = tab(SIZES[0])?;
        let name = "x".repeat(63);
        search_for(&mut client, &format!("{name} "))?;
        assert_eq!(request(&mut client, "search")?, browse(0, 0, &name)?);
        Ok(())
    })
}

#[test]
fn catalogue_search_can_acquire_focus() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = tab(size)?;
            client.click("search", |app| named(app, SEARCH))?;
            client.wait("the focus", |app| {
                let field = named(app, SEARCH);
                field.is_some() && app.world().resource::<InputFocus>().get() == field
            })?;
        }
        Ok(())
    })
}

/// A search looks in all categories and shows the details of its first result; X empties it.
#[test]
fn a_typed_name_searches_every_category_and_shows_the_first_result() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = swords(size)?;
            search_for(&mut client, "plate")?;
            assert_eq!(request(&mut client, "search")?, browse(0, 0, "plate")?);
            page(&client, vec![the_armor()])?;
            assert_eq!(request(&mut client, "details")?, Request::Catalogue(ARMOR));
            reply(
                &client,
                vec![item(ARMOR, "Plate armor", &[("Armor", "10")])],
            )?;
            client.wait("the armor", |app| visible(app).contains("Armor: 10"))?;
            assert!(row(&mut client.app, "Plate armor").is_some());
            assert!(row(&mut client.app, "Crystal sword").is_none());
            client.click("X", |app| named(app, "cyclopedia.items.clear"))?;
            client.wait("an empty list", |app| row(app, "Plate armor").is_none())?;
        }
        Ok(())
    })
}

#[test]
fn cyclopedia_items_reaches_catalogue_and_renders_confirmed_details() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, outbox| {
                outbox.bevy_market_initialize(true);
                let play = owner.play.as_ref().ok_or("play")?;
                play.link.bevy_item_details_selected(true);
                Ok(())
            })?;
            open(&mut client)?;
            go(&mut client, Subject::Character, Subject::Items)?;
            assert_eq!(request(&mut client, "categories")?, browse(0, 0, "")?);
            page(&client, all_items())?;
            client.click("Swords", |app| row(app, "Swords"))?;
            assert_eq!(request(&mut client, "swords")?, browse(0, 2, "")?);
            page(&client, vec![the_sword()])?;
            client.wait("the sword", |app| row(app, "Crystal sword").is_some())?;
            choose_sword(&mut client, Some(1_019))?;
            client.wait("the market average", |app| visible(app).contains("1,019"))?;

            // A dialog above owns the pointer and the keys.
            let list = named(&mut client.app, "cyclopedia.items.categories").ok_or("list")?;
            let blocker = client
                .app
                .world_mut()
                .spawn((GameModal, GlobalZIndex(200), Node::default()))
                .id();
            client.app.world_mut().trigger(ValueChange {
                source: list,
                value: 0_usize,
                is_final: true,
            });
            silent(&mut client, 5)?;
            client.app.world_mut().entity_mut(blocker).despawn();

            // Closing and opening again while the server owes an answer asks for nothing twice.
            client.click("Armors", |app| row(app, "Armors"))?;
            assert_eq!(request(&mut client, "armors")?, browse(0, 1, "")?);
            client.click("Close", |app| button_captioned(app, "Close"))?;
            client.wait("the closed window", |app| row(app, "Armors").is_none())?;
            assert!(!client.link()?.inspection_panel().catalogue_open);
            client.press_chord("Ctrl+Alt+I")?;
            client.wait("the open window", |app| row(app, "Armors").is_some())?;
            silent(&mut client, 5)?;
        }
        Ok(())
    })
}

/// The next page joins the list when its end is in view.
#[test]
fn scrolling_to_the_end_of_the_list_loads_the_next_page() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = tab(size)?;
            client.click("Swords", |app| row(app, "Swords"))?;
            assert_eq!(request(&mut client, "swords")?, browse(0, 2, "")?);
            let blades = |from: u32, to: u32| -> Vec<_> {
                (from..=to)
                    .map(|id| item(id, &format!("Blade {id:04}"), &[("Category", "Swords")]))
                    .collect()
            };
            for last in [10, 20] {
                let mut blades = blades(last - 9, last);
                if let Some(first) = blades.first_mut() {
                    first
                        .attributes
                        .push(("Catalogue next".into(), last.to_string()));
                }
                page(&client, blades)?;
                client.wait("the page", |app| {
                    app.world().resource::<State>().rows.len() == last as usize
                })?;
                if last == 20 {
                    // Nothing is asked for while the end is out of view.
                    silent(&mut client, 5)?;
                }
                let end = format!("Blade {last:04}");
                for _ in 0..60 {
                    if row(&mut client.app, &end).is_some() {
                        break;
                    }
                    client.wheel_over(
                        "the item list",
                        |app| named(app, "cyclopedia.items.list"),
                        -1.,
                    )?;
                }
                assert_eq!(request(&mut client, "next page")?, browse(last, 2, "")?);
            }
            page(&client, blades(21, 25))?;
            client.wait("all the rows", |app| {
                app.world().resource::<State>().rows.len() == 25
            })?;
            assert_eq!(client.link()?.inspection_panel().catalogue_next, None);
        }
        Ok(())
    })
}

#[test]
fn cyclopedia_items_pages_selected_item_drop_sources() -> TestResult {
    scenario(|| {
        let mut client = swords(SIZES[0])?;
        client.click("Crystal sword", |app| row(app, "Crystal sword"))?;
        assert_eq!(request(&mut client, "details")?, Request::Catalogue(SWORD));
        reply(&client, vec![sword_details()])?;
        for (after, creature, next) in [
            (0, "Race 5: Dragon", Some("10")),
            (10, "Race 12: Hydra", None),
        ] {
            assert_eq!(request(&mut client, "drops")?, drops(after));
            let mut attributes = vec![("Drop sources", creature)];
            attributes.extend(next.map(|next| ("Catalogue drop next", next)));
            reply(&client, vec![item(SWORD, "Crystal sword", &attributes)])?;
        }
        client.wait("both creatures by their names", |app| {
            visible(app).contains("Dropped by: Dragon, Hydra")
        })?;

        // A refused list of creatures does not look like an item that nothing drops.
        let mut client = swords(SIZES[0])?;
        client.click("Crystal sword", |app| row(app, "Crystal sword"))?;
        assert_eq!(request(&mut client, "details")?, Request::Catalogue(SWORD));
        reply(&client, vec![sword_details()])?;
        assert_eq!(request(&mut client, "drops")?, drops(0));
        respond(&client, CommandStatus::Rejected, Vec::new())?;
        client.wait("the refusal", |app| {
            reads(app, NOTICE) == "Inspection refused or invalid reply; try again"
        })
    })
}

#[test]
fn drop_sources_continue_after_inventory_inspection() -> TestResult {
    scenario(|| {
        let mut client = swords(SIZES[0])?;
        client.click("Crystal sword", |app| row(app, "Crystal sword"))?;
        assert_eq!(request(&mut client, "details")?, Request::Catalogue(SWORD));
        // More facts than the field shows, so the next page waits for the player to scroll.
        let mut long = sword_details();
        long.attributes
            .extend((1..=12).map(|fact| (format!("Fact {fact}"), "1".to_owned())));
        reply(&client, vec![long])?;
        assert_eq!(request(&mut client, "drops")?, drops(0));
        client.wait("the facts", |app| visible(app).contains("Fact 12: 1"))?;
        reply(
            &client,
            vec![item(
                SWORD,
                "Crystal sword",
                &[
                    ("Drop sources", "Race 5: Dragon"),
                    ("Catalogue drop next", "60"),
                ],
            )],
        )?;
        client.wait("the creature", |app| {
            visible(app).contains("Dropped by: Dragon")
        })?;
        silent(&mut client, 5)?;
        let inspected = Request::Item(7.try_into()?);
        assert!(client.link()?.inspect(inspected));
        assert_eq!(request(&mut client, "inspection")?, inspected);
        reply(&client, vec![sword_details()])?;
        silent(&mut client, 5)?;
        for _ in 0..40 {
            client.wheel_over("the details", |app| named(app, DETAILS), -1.)?;
        }
        assert_eq!(request(&mut client, "next drops")?, drops(60));
        Ok(())
    })
}

#[test]
fn cyclopedia_prices_shows_statistics_refusal_with_market_closed() -> TestResult {
    scenario(|| {
        let mut client = swords(SIZES[0])?;
        choose_sword(&mut client, None)?;
        client.wait("the refusal", |app| {
            reads(app, NOTICE) == "Too many market statistics requests. Please wait and try again."
        })?;
        assert!(!client.link()?.market_panel().open);
        Ok(())
    })
}

#[test]
fn selected_item_reaches_quick_loot_lists_and_container_manager() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = swords(size)?;
            choose_sword(&mut client, Some(19))?;
            client.click("the quick loot check box", |app| {
                box_of(app, "Skip when Quick Looting")
            })?;
            client.command("quick loot", |command| {
                matches!(command, PlayCommand::ServerMechanic(_)).then_some(())
            })?;
            assert_eq!(
                client.link()?.quick_loot_panel().pending,
                Some(LootAction::Add {
                    mode: Mode::Skip,
                    definition: SWORD,
                })
            );
            client.wait("the mark", |app| is_checked(app, "Skip when Quick Looting"))?;
            client.click("Manage Containers", |app| {
                button_captioned(app, "Manage Containers")
            })?;
            assert!(client.link()?.quick_loot_panel().open);
            assert!(!client.link()?.inspection_panel().catalogue_open);
        }
        Ok(())
    })
}

/// Chooses a class in the combo box.
fn class(client: &mut Client, to: &str) -> TestResult {
    client.click("the class", |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Combo)>()
            .iter(world)
            .find_map(|(entity, combo)| (combo.options == show::CLASSES).then_some(entity))
    })?;
    let index = show::CLASSES
        .iter()
        .position(|class| *class == to)
        .ok_or("class")?;
    client.click(to, |app| {
        let menu = named(app, "Combo box menu")?;
        let world = app.world();
        let frame = *world.get::<Children>(menu)?.first()?;
        let entries = *world.get::<Children>(frame)?.first()?;
        world.get::<Children>(entries)?.get(index).copied()
    })
}

#[test]
fn item_equipment_filters_match_confirmed_attributes_and_player_stats() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::{GeneralStats, TabExtension, TabView};
    scenario(|| {
        for size in SIZES {
            let mut client = swords(size)?;
            client.outbox.bevy_cyclopedia_initialize(true, true, true);
            client.click("1H", |app| filter(app, Toggle::OneHand))?;
            assert_eq!(
                request(&mut client, "equipment details")?,
                Request::Catalogue(SWORD)
            );
            reply(
                &client,
                vec![item(
                    SWORD,
                    "Crystal sword",
                    &[
                        ("Attack", "30"),
                        ("Classification", "2"),
                        ("Body Position", "both hands"),
                        ("Professions", "druid"),
                        ("Required Level", "50"),
                    ],
                )],
            )?;
            let gone = |app: &mut App| row(app, "Crystal sword").is_none();
            let back = |app: &mut App| row(app, "Crystal sword").is_some();
            client.wait("no one-handed sword", |app| {
                reads(app, NOTICE) == "No items found"
            })?;
            assert!(gone(&mut client.app));
            // The other kind takes its place, a second click ends the filter.
            client.click("2H", |app| filter(app, Toggle::TwoHands))?;
            client.wait("the two-handed sword", back)?;
            client.click("2H", |app| filter(app, Toggle::TwoHands))?;
            class(&mut client, "Class 1")?;
            client.wait("no sword of class 1", gone)?;
            class(&mut client, "Class 2")?;
            client.wait("a sword of class 2", back)?;
            client.drain();
            client.click("Level", |app| filter(app, Toggle::Level))?;
            client.command("character level", |command| match command {
                PlayCommand::Feature(command) if command.capability == 199 => Some(()),
                _ => None,
            })?;
            client.outbox.bevy_cyclopedia_result(
                &oteryn_client_runtime::raw_feature::GatedCommandResult {
                    command_id: 1,
                    server_sequence: 1,
                    status: oteryn_client_runtime::raw_feature::CommandStatus::Accepted,
                    payload: TabView::GeneralStats(GeneralStats {
                        level: 40,
                        ..Default::default()
                    })
                    .encode_extended(&TabExtension {
                        vocation_id: Some(6),
                        deaths: None,
                    })
                    .map_err(|_| "stats")?,
                },
            );
            client.wait("a level too low", gone)?;
            client.click("Level", |app| filter(app, Toggle::Level))?;
            client.wait("the sword without the filter", back)?;
            client.click("Voc.", |app| filter(app, Toggle::Vocation))?;
            client.wait("another vocation's sword", gone)?;
            // A level-up leaves the retained level stale, so the filter reads it again.
            client.drain();
            client.click("Level", |app| filter(app, Toggle::Level))?;
            client.command("the level again", |command| match command {
                PlayCommand::Feature(command) if command.capability == 199 => Some(()),
                _ => None,
            })?;
        }
        Ok(())
    })
}

/// Armour is worn, not held: its category has no use for the one-hand filter.
#[test]
fn a_category_enables_only_the_filters_it_knows() -> TestResult {
    scenario(|| {
        let mut client = swords(SIZES[0])?;
        let disabled = |app: &mut App| {
            filter(app, Toggle::OneHand)
                .is_some_and(|entity| app.world().get::<InteractionDisabled>(entity).is_some())
        };
        client.wait("filters of weapons", |app| !disabled(app))?;
        client.click("Level", |app| filter(app, Toggle::Level))?;
        client.click("Armors", |app| row(app, "Armors"))?;
        client.wait("filters of armour", disabled)?;
        // A category starts without filters.
        let level = filter(&mut client.app, Toggle::Level).ok_or("Level")?;
        assert!(client.app.world().get::<Checked>(level).is_none());
        Ok(())
    })
}

#[test]
fn selected_item_tracks_drops_and_excludes_quick_sales() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = swords(size)?;
            choose_sword(&mut client, Some(19))?;
            for tracked in [true, false] {
                client.click(TRACK, |app| box_of(app, TRACK))?;
                client.wait("the mark", |app| is_checked(app, TRACK) == tracked)?;
                let panel = client.link()?.analyser_panel();
                assert_eq!(panel.loot_tracked.contains(&SWORD), tracked);
                client.click("Skip when Quick Selling", |app| {
                    box_of(app, "Skip when Quick Selling")
                })?;
                let shop = client.link()?.npc_shop_panel();
                assert_eq!(shop.sale_exclusions.contains(&SWORD), tracked);
            }
        }
        Ok(())
    })
}

/// The own value counts first, then the chosen source, then the other one.
#[test]
fn item_valuation_uses_confirmed_market_or_entered_unit_price() -> TestResult {
    use oteryn_client_ui::npc_shop::NpcTradeSide;
    use oteryn_session::{AppliedDelta, EntityRef, SessionEvent, npc_service};
    scenario(|| {
        let mut client = swords(SIZES[0])?;
        choose_sword(&mut client, Some(19))?;
        let value = |client: &Client| -> TestResult<Option<u64>> {
            let panel = client.link()?.analyser_panel();
            Ok(panel.loot_prices.get(&SWORD).copied())
        };
        client.click("Market Average Value", |app| {
            box_of(app, "Market Average Value")
        })?;
        client.wait("one source", |app| {
            is_checked(app, "Market Average Value") && !is_checked(app, "NPC Buy Value")
        })?;
        assert_eq!(value(&client)?, Some(19));
        let first = client.link()?.loot_prices();
        let second = client.link()?.loot_prices();
        assert!(std::ptr::eq(&first[&SWORD], &second[&SWORD]));

        assert!(
            client
                .link()?
                .market_query(MarketQuery::Statistics { definition: SWORD })
        );
        let command = client.command("statistics", |command| match command {
            PlayCommand::Feature(command)
                if market_details::decode_query(&command.payload)
                    .is_ok_and(|query| query == MarketQuery::Statistics { definition: SWORD }) =>
            {
                Some(command)
            }
            _ => None,
        })?;
        client.outbox.bevy_market_reply(
            &command,
            &oteryn_session::GatedCommandResult {
                command_id: 3,
                server_sequence: 3,
                status: oteryn_session::CommandStatus::Accepted,
                payload: market_details::encode_reply(&MarketReply::Statistics(Statistics {
                    definition: SWORD,
                    as_of_us: 2_592_000_000_001,
                    since_us: 1,
                    ..default()
                }))
                .map_err(|error| format!("{error:?}"))?,
            },
        );
        assert_eq!(
            value(&client)?,
            None,
            "an empty market history clears the old quote"
        );

        client.click("NPC Buy Value", |app| box_of(app, "NPC Buy Value"))?;
        client.option_type("own value", |app| named(app, OWN), "73")?;
        client.wait("the own value", |app| reads(app, RESULT) == "73")?;
        assert_eq!(value(&client)?, Some(73));

        client.outbox.bevy_npc_shop_supported();
        let shop = |revision, count, price| {
            SessionEvent::NpcTradeWindow(AppliedDelta {
                server_sequence: revision,
                base_revision: revision - 1,
                new_revision: revision,
                value: npc_service::NpcTradeWindow {
                    open: Some((
                        EntityRef {
                            identity: [9; 16],
                            generation: 1,
                        },
                        revision,
                    )),
                    offers: vec![npc_service::NpcOffer {
                        item_definition_ref: SWORD,
                        side: NpcTradeSide::Sell,
                        count,
                        unit_price: price,
                    }],
                    details: vec![],
                },
            })
        };
        client.outbox.push(vec![shop(1, 1, 32)]);
        client.wait("the merchant", |app| {
            visible(app).contains("32 gold, this merchant")
        })?;
        assert_eq!(value(&client)?, Some(73), "a merchant keeps the own value");

        // An emptied field returns to the chosen source.
        let own = named(&mut client.app, OWN).ok_or("own value")?;
        client
            .app
            .world_mut()
            .get_mut::<EditableText>(own)
            .ok_or("own value")?
            .editor_mut()
            .set_text("");
        client.wait("the merchant's price", |app| reads(app, RESULT) == "32")?;
        assert_eq!(value(&client)?, Some(32));
        client.outbox.push(vec![shop(2, 1, 41)]);
        client.wait("the new price", |app| reads(app, RESULT) == "41")?;
        assert_eq!(value(&client)?, Some(41));

        // An item skipped in quick sales is not sold with all the others.
        let quote = client.link()?.npc_shop_panel().live.quotes()[0];
        client.drain();
        client.link()?.catalogue_loot_preference(SWORD, false, true);
        client.link()?.npc_sell_all_request(quote);
        assert!(
            client.commands.try_recv().is_err(),
            "a skipped item was sold"
        );
        client
            .link()?
            .catalogue_loot_preference(SWORD, false, false);
        client.link()?.npc_sell_all_request(quote);
        assert!(matches!(
            client.commands.try_recv()?,
            PlayCommand::NpcShop(_)
        ));
        client.outbox.push(vec![shop(3, 5, 50)]);
        client.wait("what the price covers", |app| {
            visible(app).contains("50 gold (5×), this merchant")
        })?;
        Ok(())
    })
}

#[path = "batch24_value.rs"]
mod batch24_value;
#[path = "batch35_lists.rs"]
mod batch35_lists;
#[path = "filter_cases.rs"]
mod filter_cases;
#[path = "input_message_tests.rs"]
mod input_message_tests;
