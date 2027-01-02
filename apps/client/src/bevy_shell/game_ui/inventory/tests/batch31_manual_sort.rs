//! Manual Sort Mode by its key and a real drag inside a bag of the whole client.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, scenario};
use oteryn_client_runtime::container_tree::{ContainerView, ContainerViews};
use oteryn_session::item_movement::MoveRequest;

const BAG: u64 = 50;

/// A client with the capability and an open bag: five items in eight cells, so that both rows show.
fn client(size: [u32; 2]) -> TestResult<Client> {
    Client::new(size, |owner, outbox| {
        // The battle list would share the sidebar's height with the bag.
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
                equipment: Vec::new(),
            }),
            Some(ContainerViews {
                views: vec![ContainerView {
                    view_id: 0,
                    container_handle: BAG.try_into()?,
                    parent_handle: None,
                    capacity: 8,
                    entries: vec![
                        entry(11, 7)?,
                        entry(12, 3)?,
                        entry(13, 2)?,
                        entry(14, 1)?,
                        entry(15, 1)?,
                    ],
                    browse: None,
                }],
            }),
            false,
            true,
        );
        PlayLink::bevy_manual_sort_fixture(outbox, true);
        Ok(())
    })
}

/// The cell of the bag at this place in reading order, as it stands on the screen.
fn cell(app: &mut App, index: usize) -> Option<Entity> {
    let world = app.world_mut();
    let mut cells: Vec<_> = world
        .query::<(Entity, &Slot, &bevy::ui::UiGlobalTransform)>()
        .iter(world)
        .filter(|(_, slot, _)| matches!(slot.location, Location::Container { view: 0, .. }))
        .map(|(entity, _, at)| (entity, at.translation))
        .collect();
    cells.sort_by(|(_, a), (_, b)| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    cells.get(index).map(|(entity, _)| *entity)
}

#[test]
fn the_sort_key_makes_a_drag_in_a_bag_keep_the_cell_until_it_is_pressed_again() -> TestResult {
    scenario(|| {
        for size in SIZES {
            for (presses, kept) in [(0, None), (1, Some(5)), (2, None)] {
                let mut client = client(size)?;
                // The game starts with the chat on, and then Shift+S is a letter for the chat.
                client
                    .link()?
                    .chat_set_mode(oteryn_client_ui::chat::ComposerMode::Off);
                client.app.update();
                for _ in 0..presses {
                    client.press_chord("SHIFT+S")?;
                    client.app.update();
                }
                client.drain();
                client.drag(
                    ("the first item", |app| cell(app, 0)),
                    ("the sixth cell", |app| cell(app, 5)),
                )?;
                let outbox = client.outbox.clone();
                let request =
                    client.command("item move", |command| outbox.fixture_item_move(&command))?;
                assert_eq!(
                    request,
                    MoveRequest {
                        source: 11.try_into()?,
                        destination: ItemMoveDestination::Container(BAG.try_into()?, kept),
                        count: None,
                    },
                    "after {presses} presses"
                );
            }
        }
        Ok(())
    })
}
