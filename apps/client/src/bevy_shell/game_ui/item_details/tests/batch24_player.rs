//! Inspect on a player's menu asks for that player and lists the worn slots of the reply.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, actor, scenario, show_actors};
use oteryn_renderer::TileCoord;
use oteryn_session::EntityKind;

pub(super) const TARGET: EntityRef = EntityRef {
    identity: [4; 16],
    generation: 8,
};

pub(super) fn control(app: &mut App, kind: Kind) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| (control.kind == kind).then_some(entity))
}

/// The worn slots of the window: the pictures in each and whether it is the chosen one.
fn worn(app: &mut App) -> Vec<(Vec<u16>, bool)> {
    let world = app.world_mut();
    let mut cells: Vec<_> = world
        .query::<(Entity, &Control, Has<Outline>)>()
        .iter(world)
        .filter_map(|(entity, control, chosen)| match control.kind {
            Kind::Select(index) => Some((index, entity, chosen)),
            _ => None,
        })
        .collect();
    cells.sort_unstable_by_key(|(index, ..)| *index);
    cells
        .into_iter()
        .map(|(_, entity, chosen)| (item_facts::pictures_in(app, entity), chosen))
        .collect()
}

/// The request for the target's equipment, the only command the client may send.
pub(super) fn expect_request(client: &mut Client) -> TestResult {
    let command = client.command("inspection", |command| match command {
        PlayCommand::ServerMechanic(command) if command.capability == 132 => Some(command),
        _ => None,
    })?;
    let mut entity = vec![10, 16];
    entity.extend([4; 16]);
    entity.extend([16, 8]);
    let expected = encode_request(Request::Player(TARGET)).map_err(|error| format!("{error:?}"))?;
    assert_eq!((command.command_type, &command.payload), (153, &expected));
    assert!(
        command.payload.ends_with(&entity),
        "the clicked player: {:?}",
        command.payload
    );
    Ok(())
}

#[test]
fn inspecting_a_player_shows_every_worn_slot_of_the_reply() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let target = actor(EntityKind::Player, TARGET, "Partner", [101, 100]);
            let mut client = Client::new(size, |owner, _| {
                owner
                    .play
                    .as_ref()
                    .ok_or("play")?
                    .link
                    .bevy_item_details_selected(true);
                show_actors(owner, vec![target])
            })?;
            client.right_click_tile(TileCoord::new(101, 100))?;
            client.choose("Inspect")?;
            expect_request(&mut client)?;

            // `gameplay_transport::inspection` of the server sends the worn slots in order and
            // the backpack as slot 10.
            let mut equipment = reply("Steel Helmet");
            equipment.items = [
                (1, "Steel Helmet", "Armor", "6"),
                (4, "Spike Sword", "Attack", "24"),
                (10, "Backpack", "Volume", "20"),
            ]
            .map(|(slot, name, label, value)| InspectedItem {
                slot,
                definition_ref: 40 + u32::from(slot),
                count: 1,
                tier: 0,
                name: name.into(),
                attributes: vec![(label.into(), value.into())],
            })
            .into();
            response(client.link()?, &equipment)?;
            client.wait("the equipment list", |app| worn(app).len() == 3)?;
            // Head, right hand and backpack, each with the picture of its item.
            let picture = |definition| {
                crate::play::PlayLink::definition_appearance(definition)
                    .into_iter()
                    .collect::<Vec<_>>()
            };
            assert!(!picture(41).is_empty(), "the test items have pictures");
            assert_eq!(
                worn(&mut client.app),
                [
                    (picture(41), true),
                    (picture(44), false),
                    (picture(50), false),
                ]
            );
            assert!(visible(&mut client.app).contains("Inspecting Steel Helmet"));

            client.click_scrolled("the weapon slot", |app| control(app, Kind::Select(1)))?;
            client.wait("the weapon's own text", |app| {
                let text = visible(app);
                text.contains("Inspecting Spike Sword")
                    && text.contains("Attack: 24")
                    && !text.contains("Armor: 6")
            })?;

            // The player took the permission back before the second look.
            client.click("Refresh", |app| control(app, Kind::Refresh))?;
            expect_request(&mut client)?;
            response(client.link()?, &Reply::refused(6))?;
            client.option_reads("Permission denied")?;
            assert!(worn(&mut client.app).is_empty(), "no equipment is left");
        }
        Ok(())
    })
}
