//! Inspect on a player's menu asks for that player and lists the worn slots of the reply.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, actor, scenario, show_actors};
use oteryn_renderer::TileCoord;
use oteryn_session::EntityKind;

const TARGET: EntityRef = EntityRef {
    identity: [4; 16],
    generation: 8,
};

fn control(app: &mut App, kind: Kind) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| (control.kind == kind).then_some(entity))
}

/// The slot rows from the first to the last one.
fn rows(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let mut rows: Vec<_> = world
        .query::<(&Control, &Children)>()
        .iter(world)
        .filter_map(|(control, children)| match control.kind {
            Kind::Select(index) => Some((index, children.first().copied()?)),
            _ => None,
        })
        .collect();
    rows.sort_unstable_by_key(|(index, _)| *index);
    rows.into_iter()
        .filter_map(|(_, label)| world.get::<Text>(label).map(|text| text.0.clone()))
        .collect()
}

/// The request for the target's equipment, the only command the client may send.
fn expect_request(client: &mut Client) -> TestResult {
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
fn inspecting_a_player_lists_every_worn_slot_of_the_reply() -> TestResult {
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
            client.wait("the equipment list", |app| rows(app).len() == 3)?;
            assert_eq!(
                rows(&mut client.app),
                [
                    "> Slot 1: Steel Helmet ×1",
                    "Slot 4: Spike Sword ×1",
                    "Slot 10: Backpack ×1",
                ]
            );
            assert!(visible(&mut client.app).contains("Inspecting Steel Helmet"));

            client.click_scrolled("the weapon row", |app| control(app, Kind::Select(1)))?;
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
            assert!(rows(&mut client.app).is_empty(), "no equipment is left");
        }
        Ok(())
    })
}
