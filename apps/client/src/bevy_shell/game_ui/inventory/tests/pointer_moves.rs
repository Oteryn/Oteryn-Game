//! Item moves between the slots the client lays out itself, dragged with a real pointer.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, scenario};
use oteryn_client_runtime::container_tree::{ContainerView, ContainerViews};
use oteryn_session::item_movement::{EquippedItem, MoveRequest};

/// The open container's own handle.
const BAG: u64 = 50;

/// A client showing the equipment and one open container of eight cells.
fn client(size: [u32; 2], head: Option<ItemEntry>, bag: Vec<ItemEntry>) -> TestResult<Client> {
    Client::new(size, move |owner, outbox| {
        // The battle list would share the sidebar's height with the container.
        owner
            .settings
            .preferences
            .visible_panels
            .retain(|panel| panel != "battle");
        PlayLink::bevy_items_fixture(
            outbox,
            Some(CharacterInventory {
                main_backpack: None,
                entries: Vec::new(),
                equipment: head
                    .into_iter()
                    .map(|item| EquippedItem {
                        slot: EquipmentSlot::Head,
                        item,
                    })
                    .collect(),
            }),
            Some(ContainerViews {
                views: vec![ContainerView {
                    view_id: 0,
                    container_handle: BAG.try_into()?,
                    parent_handle: None,
                    capacity: 8,
                    entries: bag,
                    browse: None,
                }],
            }),
            false,
            true,
        );
        Ok(())
    })
}

/// The first wanted slot as the player reads the screen. The order of a query changes when a
/// slot gains a component, for example under the pointer.
fn find(app: &mut App, wanted: impl Fn(&Slot) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Slot, &bevy::ui::UiGlobalTransform)>()
        .iter(world)
        .filter(|(_, slot, _)| wanted(slot))
        .min_by(|(_, _, a), (_, _, b)| {
            let (a, b) = (a.translation, b.translation);
            a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x))
        })
        .map(|(entity, _, _)| entity)
}

fn head(app: &mut App) -> Option<Entity> {
    find(app, |slot| {
        slot.location == Location::Equipment(EquipmentSlot::Head)
    })
}

/// The container cell that holds an item, or the first empty one.
fn cell(app: &mut App, filled: bool) -> Option<Entity> {
    find(app, |slot| {
        matches!(slot.location, Location::Container { view: 0, .. })
            && slot.item.is_some() == filled
    })
}

fn moved(client: &mut Client) -> TestResult<MoveRequest> {
    let outbox = client.outbox.clone();
    client.command("item move", |command| outbox.fixture_item_move(&command))
}

#[test]
fn item_dragged_from_the_container_window_moves_to_the_head_slot() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let item = entry(7, 1)?;
            let mut client = client(size, None, vec![item])?;
            client.drag(
                ("the container item", |app| cell(app, true)),
                ("the head slot", head),
            )?;
            assert_eq!(
                moved(&mut client)?,
                MoveRequest {
                    source: item.handle,
                    destination: ItemMoveDestination::Equipment(EquipmentSlot::Head),
                    count: None,
                }
            );
        }
        Ok(())
    })
}

#[test]
fn item_dragged_from_the_head_slot_moves_to_an_empty_container_cell() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let item = entry(8, 1)?;
            let mut client = client(size, Some(item), Vec::new())?;
            client.drag(
                ("the worn item", head),
                ("the first empty container cell", |app| cell(app, false)),
            )?;
            // Without manual sorting the server places the item, so no cell index is sent.
            assert_eq!(
                moved(&mut client)?,
                MoveRequest {
                    source: item.handle,
                    destination: ItemMoveDestination::Container(BAG.try_into()?, None),
                    count: None,
                }
            );
        }
        Ok(())
    })
}

/// The appearance the tests below declare as a container.
const POUCH_LOOK: u16 = 2853;

/// The reference server puts an item dropped on a bag into that bag, closed or not.
#[test]
fn item_dropped_on_a_closed_bag_moves_into_that_bag() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let item = entry(7, 1)?;
            let pouch = ItemEntry {
                appearance_id: POUCH_LOOK,
                ..entry(9, 1)?
            };
            let mut client = client(size, None, vec![item, pouch])?;
            client
                .app
                .world_mut()
                .non_send_mut::<HostOwner>()
                .play
                .as_mut()
                .ok_or("play")?
                .view
                .fixture_container(POUCH_LOOK);
            let holding = |handle| {
                move |app: &mut App| {
                    find(app, |slot| {
                        slot.item.is_some_and(|item| item.handle == handle)
                    })
                }
            };
            client.drag(
                ("the item", holding(item.handle)),
                ("the closed bag", holding(pouch.handle)),
            )?;
            assert_eq!(
                moved(&mut client)?,
                MoveRequest {
                    source: item.handle,
                    destination: ItemMoveDestination::Container(pouch.handle, None),
                    count: None,
                }
            );
        }
        Ok(())
    })
}
