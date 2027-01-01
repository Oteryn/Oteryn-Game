//! A category filter and an own value of the item list, in the whole client.
use super::*;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, scenario},
    game_ui::analyser,
};
use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};
use oteryn_client_ui::analyser::Tool;
use oteryn_session::{
    AppliedDelta, GatedCommandResult, SessionEvent,
    analyser_catalogue::{ItemInfo, encode_reply},
    analyser_transport::{AnalyserFact, AnalyserItemCount},
};
use std::num::{NonZeroU16, NonZeroU32};

const ARMOR: u32 = 11;
const SWORD: u32 = 22;

fn control(app: &mut App, action: Action) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| (control.action == action).then_some(entity))
}

fn price_field(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<OwnPrice>>()
        .iter(world)
        .next()
}

/// The first page of a category without a search text; category 0 is every item.
fn expect_query(client: &mut Client, category: u8) -> TestResult {
    let payload = client.command("item query", |command| match command {
        PlayCommand::ServerMechanic(command) if command.capability == 132 => Some(command.payload),
        _ => None,
    })?;
    assert_eq!(payload, [50, 6, 1, 0, 0, 0, 0, category | 128]);
    Ok(())
}

/// `inspection::catalogue::project` of the server sends the matching items in this form, with
/// the names of all categories in the first one.
fn answer(client: &Client, id: u64, items: &[(u32, &str, &str)]) -> TestResult {
    let mut items: Vec<_> = items
        .iter()
        .map(|(reference, name, category)| wire::InspectedItem {
            slot: 0,
            definition_ref: *reference,
            count: 1,
            tier: 0,
            name: (*name).into(),
            attributes: vec![("Category".into(), (*category).into())],
        })
        .collect();
    if let Some(first) = items.first_mut() {
        first
            .attributes
            .push(("Catalogue categories".into(), "Armors|Swords".into()));
    }
    let payload = wire::encode_reply(&wire::Reply {
        status: 1,
        requests: vec![],
        catalogue: None,
        items,
    })
    .map_err(|error| format!("{error:?}"))?;
    respond(client, id, CommandStatus::Accepted, payload)
}

fn respond(client: &Client, id: u64, status: CommandStatus, payload: Vec<u8>) -> TestResult {
    client
        .link()?
        .bevy_item_details_response(&ServerMechanicResponse {
            command_id: id,
            server_sequence: id,
            status,
            payload,
        });
    Ok(())
}

/// Two swords and 77 gold lie in the loot analyser, which knows that the sword is no coin.
fn loot_two_swords(client: &mut Client) -> TestResult {
    client
        .outbox
        .push(vec![SessionEvent::AnalyserFacts(AppliedDelta {
            server_sequence: 1,
            base_revision: 1,
            new_revision: 2,
            value: vec![AnalyserFact::KillLoot {
                race: None,
                corpse_items: vec![AnalyserItemCount {
                    item_type: NonZeroU32::new(SWORD).ok_or("item")?,
                    count: NonZeroU16::new(2).ok_or("count")?,
                }],
                gold: 77,
            }],
        })]);
    analyser::open(client.app.world().non_send::<HostOwner>(), Tool::Loot);
    client.command("item names", |command| match command {
        PlayCommand::Feature(command) if command.kind == 734 => Some(()),
        _ => None,
    })?;
    client
        .outbox
        .analyser_catalogue_result(&GatedCommandResult {
            command_id: 1,
            server_sequence: 2,
            status: oteryn_session::CommandStatus::Accepted,
            payload: encode_reply(&[ItemInfo {
                item_type: SWORD,
                name: "Crystal sword".into(),
                coin_worth: 0,
            }])?,
        });
    client.wait("the loot without a price", |app| {
        visible(app).contains("Valued loot: 77 ")
    })
}

#[test]
fn a_category_filters_the_items_and_an_own_value_counts_in_the_loot() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, outbox| {
                outbox.bevy_analyser_initialize();
                owner
                    .play
                    .as_ref()
                    .ok_or("play")?
                    .link
                    .bevy_item_details_selected(true);
                Ok(())
            })?;
            loot_two_swords(&mut client)?;
            client.link()?.item_catalogue_open();
            expect_query(&mut client, 0)?;
            let all = [
                (SWORD, "Crystal sword", "Swords"),
                (ARMOR, "Plate armor", "Armors"),
            ];
            answer(&client, 1, &all)?;
            client.wait("both items", |app| {
                control(app, Action::Select(ARMOR)).is_some()
                    && control(app, Action::Select(SWORD)).is_some()
            })?;

            let next = |app: &mut App| control(app, Action::Category(false));
            client.click_scrolled("Next category", next)?;
            expect_query(&mut client, 1)?;
            respond(&client, 2, CommandStatus::Rejected, Vec::new())?;
            client.wait("the refusal", |app| {
                visible(app).contains("Inspection refused or invalid reply; try again")
                    && control(app, Action::Select(SWORD)).is_some()
            })?;

            client.click_scrolled("Next category", next)?;
            expect_query(&mut client, 2)?;
            answer(&client, 3, &all[..1])?;
            client.wait("only the swords", |app| {
                visible(app).contains("Category: Swords")
                    && control(app, Action::Select(SWORD)).is_some()
                    && control(app, Action::Select(ARMOR)).is_none()
            })?;

            client.click_scrolled("Crystal sword", |app| control(app, Action::Select(SWORD)))?;
            let own = |app: &mut App| control(app, Action::OwnValue);
            client.option_type("own value", price_field, "25x")?;
            client.click_scrolled("Use own value", own)?;
            client.wait("the bad price", |app| {
                visible(app).contains("Enter a price as a whole number")
            })?;
            assert!(visible(&mut client.app).contains("Valued loot: 77 "));

            client.option_type("own value", price_field, "250")?;
            client.click_scrolled("Use own value", own)?;
            client.wait("the own value here and in the loot analyser", |app| {
                let text = visible(app);
                // 77 gold and two swords of 250.
                text.contains("Loot unit value: 250 gold (Own)")
                    && text.contains("Valued loot: 577 ")
            })?;
        }
        Ok(())
    })
}
