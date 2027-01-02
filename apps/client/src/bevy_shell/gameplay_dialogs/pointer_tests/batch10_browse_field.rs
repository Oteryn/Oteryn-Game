//! Browse Field in the menu of a clicked tile: the request at once and the window of the reply.
use super::*;
use crate::play::PlayLink;
use oteryn_session::{
    AppliedDelta, CharacterInventory, CommandStatus, GatedCommandResult, ItemEntry, SessionEvent,
    browse_field::{
        BrowseFieldIntent, BrowseFieldPage, CAPABILITY_BROWSE_FIELD_V1,
        COMMAND_TYPE_BROWSE_FIELD_INTENT, decode_browse_field_intent,
    },
    container_tree::{
        ContainerView, ContainerViewOutcome, ContainerViews, encode_container_view_result,
    },
    item_view::WorldTilePosition,
};

/// The tile the player clicks, one step from the character.
const TILE: WorldTilePosition = WorldTilePosition {
    x: FRIEND_TILE.x,
    y: FRIEND_TILE.y,
    floor: FLOOR,
};

/// The title of the field window. The menu entry of the same name is gone when this looks.
fn field_title(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Text)>()
        .iter(world)
        .find(|(_, text)| text.0 == "Browse Field")
        .map(|(entity, _)| entity)
}

/// OTClient's `createThingMenu` sends `g_game.browseField(pos)`; the server opens the window.
#[test]
fn browse_field_asks_for_the_clicked_tile_and_the_reply_opens_its_window() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, outbox| {
                meet_on_an_item(owner, outbox)?;
                // The sidebar needs the height for the field window.
                owner
                    .settings
                    .preferences
                    .visible_panels
                    .retain(|panel| panel != "battle" && panel != "minimap");
                PlayLink::bevy_items_fixture(
                    outbox,
                    Some(CharacterInventory::default()),
                    Some(ContainerViews { views: Vec::new() }),
                    false,
                    true,
                );
                outbox.bevy_browse_field_supported();
                Ok(())
            })?;
            choose(&mut client, ModifiersState::CONTROL, "Browse Field")?;
            let asked = client.command("browse field", |command| match command {
                PlayCommand::ServerMechanic(command)
                    if (command.capability, command.command_type)
                        == (CAPABILITY_BROWSE_FIELD_V1, COMMAND_TYPE_BROWSE_FIELD_INTENT) =>
                {
                    decode_browse_field_intent(&command.payload).ok()
                }
                _ => None,
            })?;
            assert_eq!(asked, BrowseFieldIntent::Open { position: TILE });
            assert!(
                field_title(&mut client.app).is_none(),
                "the window waits for the server"
            );

            client.outbox.bevy_browse_field_result(&GatedCommandResult {
                command_id: 1,
                server_sequence: 2,
                status: CommandStatus::Accepted,
                payload: encode_container_view_result(ContainerViewOutcome::Opened),
            });
            client
                .outbox
                .push(vec![SessionEvent::ContainerViews(AppliedDelta {
                    server_sequence: 3,
                    base_revision: 1,
                    new_revision: 2,
                    value: ContainerViews {
                        views: vec![ContainerView {
                            view_id: 0,
                            container_handle: 50.try_into()?,
                            parent_handle: None,
                            capacity: 30,
                            entries: vec![ItemEntry {
                                handle: 51.try_into()?,
                                item_definition_ref: 3031.try_into()?,
                                appearance_id: 0,
                                count: 5.try_into()?,
                                sub_type: 0,
                            }],
                            browse: Some(BrowseFieldPage {
                                position: TILE,
                                index: 0,
                                total: 1,
                            }),
                        }],
                    },
                })]);
            client.shown("the field window", field_title)?;
        }
        Ok(())
    })
}
