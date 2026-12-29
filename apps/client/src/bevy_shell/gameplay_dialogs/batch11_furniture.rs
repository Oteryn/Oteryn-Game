//! Rotate, Wrap and Unwrap of one of two items that lie side by side, in the whole client.
use crate::{
    bevy_shell::{
        click_harness::{
            Client, SIZES, TestResult, actor, player_keys::button_captioned, scenario, show_actors,
        },
        owner::HostOwner,
    },
    combat_input::PlayCommand,
    play::Outbox,
};
use oteryn_client_runtime::raw_feature::{
    CommandStatus, FeatureCommand, GatedCommandResult, house_wrap,
};
use oteryn_renderer::TileCoord;
use oteryn_session::{
    EntityDetail, EntityKind, EntityRef, WorldSpatialEntity, item_rotate,
    world_context::world_object::UseTarget,
};

/// Where the two items lie, and the handles that the session gave them.
const ITEMS: [(TileCoord, u8); 2] = [
    (TileCoord { x: 101, y: 100 }, 7),
    (TileCoord { x: 99, y: 100 }, 8),
];
/// This object has the rotate flag in the pinned appearances.
const ROTATABLE: u16 = 2025;

fn furnish(owner: &mut HostOwner, outbox: &Outbox) -> TestResult {
    let mut items = Vec::new();
    for (tile, handle) in ITEMS {
        items.push(WorldSpatialEntity {
            display_name: None,
            detail: EntityDetail::ObjectWithAppearance {
                item_definition_ref: 42,
                quantity: 1,
                item_handle: Some(u64::from(handle).try_into()?),
                appearance_id: ROTATABLE.try_into()?,
            },
            ..actor(
                EntityKind::GroundItem,
                EntityRef {
                    identity: [handle; 16],
                    generation: 0,
                },
                "",
                [tile.x, tile.y],
            )
        });
    }
    outbox.bevy_world_look_selected();
    show_actors(owner, items)?;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let play = owner.play.as_mut().ok_or("play")?;
    play.view.prime_icon_assets(root);
    Ok(())
}

fn feature(client: &mut Client) -> TestResult<FeatureCommand> {
    client.command("feature", |command| match command {
        PlayCommand::Feature(command) => Some(command),
        _ => None,
    })
}

#[test]
fn rotate_in_the_menu_names_the_clicked_one_of_two_items() -> TestResult {
    scenario(|| {
        for size in SIZES {
            for (tile, handle) in ITEMS {
                let mut client = Client::new(size, |owner, outbox| {
                    outbox.bevy_item_rotate_selected();
                    furnish(owner, outbox)
                })?;
                client.right_click_tile(tile)?;
                client.choose("Rotate")?;
                let command = feature(&mut client)?;
                assert_eq!(
                    (command.capability, command.kind),
                    (
                        item_rotate::CAPABILITY_ITEM_ROTATE_V1,
                        item_rotate::COMMAND_TYPE_ITEM_ROTATE
                    )
                );
                assert_eq!(
                    item_rotate::decode(&command.payload),
                    Ok(UseTarget::Item(u64::from(handle).try_into()?))
                );
            }
        }
        Ok(())
    })
}

/// The server's list of the house has a furniture kit to unwrap and an oven to wrap.
fn catalogue(tile: TileCoord) -> house_wrap::Catalogue {
    let entry = |(_, handle): (TileCoord, u8), action, name: &str| house_wrap::CatalogueEntry {
        item: [handle; 16],
        revision: u64::from(handle),
        action,
        name: name.into(),
    };
    let [first, second] = ITEMS;
    house_wrap::Catalogue {
        page: 0,
        more: false,
        acl_revision: 4,
        position: [tile.x, tile.y, 7],
        entries: vec![
            entry(first, house_wrap::Action::Unwrap, "furniture kit"),
            entry(second, house_wrap::Action::Wrap, "oven"),
        ],
    }
}

#[test]
fn wrap_and_unwrap_in_the_menu_act_on_the_clicked_one_of_two_items() -> TestResult {
    scenario(|| {
        for size in SIZES {
            for (index, (tile, handle)) in ITEMS.into_iter().enumerate() {
                let mut client = Client::new(size, |owner, outbox| {
                    outbox.bevy_house_extensions_selected();
                    furnish(owner, outbox)
                })?;
                client.right_click_tile(tile)?;
                client.choose("Wrap/Unwrap")?;
                let query = feature(&mut client)?;
                assert_eq!(house_wrap::decode_catalogue_query(&query.payload), Some(0));
                let catalogue = catalogue(tile);
                let payload = catalogue
                    .encode_with_handles(|item| u64::from(item[0]).try_into().ok())
                    .ok_or("catalogue")?;
                client.outbox.bevy_properties_result(
                    &query,
                    &GatedCommandResult {
                        command_id: 1,
                        server_sequence: 1,
                        status: CommandStatus::Accepted,
                        payload,
                    },
                );
                // The first press shows what will happen, the second one does it.
                let button = |app: &mut bevy::prelude::App| button_captioned(app, "Wrap / place");
                client.click("Wrap / place", button)?;
                client.wait("the review", |app| {
                    let owner = app.world().non_send::<HostOwner>();
                    owner.play.as_ref().is_some_and(|play| {
                        play.link
                            .house_furniture_panel()
                            .feedback
                            .contains("Press Wrap / place again to confirm")
                    })
                })?;
                client.click("Wrap / place", button)?;
                let request = catalogue.request(index).ok_or("request")?;
                assert_eq!(
                    feature(&mut client)?.payload,
                    request.encode_with_handle(u64::from(handle).try_into()?)
                );
            }
        }
        Ok(())
    })
}
