//! Open bags under a real pointer: moves between two windows, the split amount and Up.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, scenario};
use crate::bevy_shell::game_ui::{
    hud_panes::{Widget, WidgetFrame},
    inventory::amount::Field,
};
use crate::combat_input::PlayCommand;
use bevy::{
    input::{
        ButtonState,
        keyboard::{Key, KeyboardInput},
    },
    text::EditableText,
    window::PrimaryWindow,
};
use oteryn_client_runtime::container_tree::{ContainerView, ContainerViews};
use oteryn_session::{ItemHandle, container_tree::ContainerViewIntent, item_movement::MoveRequest};

const BACKPACK: u64 = 60;
const BAG_A: u64 = 50;
const BAG_B: u64 = 51;

fn bag(
    view_id: u8,
    handle: u64,
    parent: Option<u64>,
    entries: Vec<ItemEntry>,
) -> TestResult<ContainerView> {
    Ok(ContainerView {
        view_id,
        container_handle: handle.try_into()?,
        parent_handle: parent.map(ItemHandle::try_from).transpose()?,
        capacity: 4,
        entries,
        browse: None,
    })
}

/// A client whose sidebar shows only the inventory and the open bags.
fn client(size: [u32; 2], views: Vec<ContainerView>, counted: bool) -> TestResult<Client> {
    Client::new(size, move |owner, outbox| {
        owner
            .settings
            .preferences
            .visible_panels
            .retain(|panel| panel != "battle" && panel != "minimap");
        PlayLink::bevy_items_fixture(
            outbox,
            Some(CharacterInventory {
                main_backpack: Some(entry(BACKPACK, 1)?),
                entries: Vec::new(),
                equipment: Vec::new(),
            }),
            Some(ContainerViews { views }),
            counted,
            true,
        );
        Ok(())
    })
}

/// The cells of one bag window, in reading order.
fn cells(app: &mut App, view_id: u8) -> Vec<(Entity, Slot)> {
    let world = app.world_mut();
    let mut found = world
        .query::<(Entity, &Slot, &bevy::ui::UiGlobalTransform)>()
        .iter(world)
        .filter(|(_, slot, _)| {
            matches!(slot.location, Location::Container { view, .. } if view == view_id)
        })
        .map(|(entity, slot, place)| (entity, *slot, place.translation))
        .collect::<Vec<_>>();
    found.sort_by(|(_, _, a), (_, _, b)| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    found
        .into_iter()
        .map(|(entity, slot, _)| (entity, slot))
        .collect()
}

fn cell(app: &mut App, view: u8, index: usize) -> Option<Entity> {
    cells(app, view).get(index).map(|(entity, _)| *entity)
}

fn control(app: &mut App, wanted: impl Fn(&Control) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| wanted(control).then_some(entity))
}

/// The uppermost node of that name.
fn named(app: &mut App, wanted: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Name, &bevy::ui::UiGlobalTransform)>()
        .iter(world)
        .filter(|(_, name, _)| name.as_str() == wanted)
        .min_by(|(_, _, a), (_, _, b)| a.translation.y.total_cmp(&b.translation.y))
        .map(|(entity, _, _)| entity)
}

fn moved(client: &mut Client) -> TestResult<MoveRequest> {
    let outbox = client.outbox.clone();
    client.command("item move", |command| outbox.fixture_item_move(&command))
}

/// The amount in the open split window.
fn amount(app: &mut App) -> Option<String> {
    let world = app.world_mut();
    world
        .query_filtered::<&EditableText, With<Field>>()
        .iter(world)
        .next()
        .map(|editor| editor.value().to_string())
}

/// Presses Enter as the window backend reports it.
fn enter(client: &mut Client) -> TestResult {
    let world = client.app.world_mut();
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(world)?;
    world.write_message(KeyboardInput {
        key_code: KeyCode::Enter,
        logical_key: Key::Enter,
        state: ButtonState::Pressed,
        text: None,
        repeat: false,
        window,
    });
    client.app.update();
    Ok(())
}

#[test]
fn second_item_of_one_bag_dragged_onto_another_bag_moves_there() -> TestResult {
    scenario(|| {
        let items = [entry(7, 1)?, entry(8, 1)?, entry(9, 1)?];
        let views = vec![
            bag(0, BAG_A, None, items.to_vec())?,
            bag(1, BAG_B, None, vec![entry(10, 1)?])?,
        ];
        // Two bag windows and the equipment need the taller window.
        let mut client = client([1920, 1080], views, false)?;
        client.drag(
            ("the second item of bag A", |app| cell(app, 0, 1)),
            ("the free cell of bag B", |app| cell(app, 1, 1)),
        )?;
        assert_eq!(
            moved(&mut client)?,
            MoveRequest {
                source: items[1].handle,
                destination: ItemMoveDestination::Container(BAG_B.try_into()?, None),
                count: None,
            }
        );
        Ok(())
    })
}

#[test]
fn an_item_dropped_on_a_container_title_goes_into_that_container() -> TestResult {
    scenario(|| {
        let item = entry(7, 1)?;
        let views = vec![
            bag(0, BAG_A, None, vec![item])?,
            bag(1, BAG_B, None, vec![entry(10, 1)?])?,
        ];
        let mut client = client([1920, 1080], views, false)?;
        client.drag(
            ("the item of bag A", |app| cell(app, 0, 0)),
            ("the title of bag B", |app| {
                let world = app.world_mut();
                world
                    .query::<(&WidgetFrame, &Children)>()
                    .iter(world)
                    .find(|(frame, _)| frame.0 == Widget::Container(1))
                    .and_then(|(_, children)| children.iter().next())
            }),
        )?;
        assert_eq!(
            moved(&mut client)?,
            MoveRequest {
                source: item.handle,
                destination: ItemMoveDestination::Container(BAG_B.try_into()?, None),
                count: None,
            }
        );
        Ok(())
    })
}

#[test]
fn an_item_dropped_on_an_empty_backpack_well_goes_into_the_backpack() -> TestResult {
    scenario(|| {
        let item = entry(7, 1)?;
        let mut client = client([1920, 1080], vec![bag(0, BAG_A, None, vec![item])?], false)?;
        // The closed backpack shows its places once it holds something.
        PlayLink::bevy_items_fixture(
            &client.outbox,
            Some(CharacterInventory {
                main_backpack: Some(entry(BACKPACK, 1)?),
                entries: vec![entry(70, 1)?],
                equipment: Vec::new(),
            }),
            Some(ContainerViews {
                views: vec![bag(0, BAG_A, None, vec![item])?],
            }),
            false,
            true,
        );
        client.drag(
            ("the item of the bag", |app| cell(app, 0, 0)),
            ("an empty backpack well", |app| {
                let world = app.world_mut();
                world
                    .query::<(
                        Entity,
                        &Name,
                        &ComputedNode,
                        &UiGlobalTransform,
                        Option<&bevy::ui::CalculatedClip>,
                    )>()
                    .iter(world)
                    .filter(|(_, name, ..)| name.as_str() == "Backpack well")
                    // The first row that the pointer can reach.
                    .filter(|(_, _, node, at, clip)| {
                        !node.is_empty()
                            && clip.is_none_or(|clip| clip.contains_point(at.translation))
                    })
                    // The places of one row share their height, so the leftmost decides.
                    .min_by(|one, other| {
                        let (one, other) = (one.3.translation, other.3.translation);
                        one.y.total_cmp(&other.y).then(one.x.total_cmp(&other.x))
                    })
                    .map(|(entity, ..)| entity)
            }),
        )?;
        let asked = moved(&mut client)?;
        assert_eq!(asked.source, item.handle);
        assert_eq!(asked.count, None);
        assert!(
            matches!(asked.destination, ItemMoveDestination::MainBackpack)
                || asked.destination == ItemMoveDestination::Container(BACKPACK.try_into()?, None),
            "{asked:?}"
        );
        Ok(())
    })
}

#[test]
fn the_container_menu_sorts_the_container_by_name() -> TestResult {
    scenario(|| {
        let views = vec![bag(3, BAG_A, None, vec![entry(7, 1)?, entry(8, 1)?])?];
        let mut client = client([1920, 1080], views, false)?;
        client.outbox.bevy_sort_fixture();
        client.click("the menu button", |app| {
            named(app, "inventory.container.3.menu")
        })?;
        client.click("sort by name", |app| {
            // The first entry of the menu sorts ascending by name.
            named(app, "inventory.container.3.sort")
        })?;
        let asked = client.command("container sort", |command| match command {
            PlayCommand::Feature(command) => Some(command),
            _ => None,
        })?;
        assert_eq!(asked.kind, 168);
        assert_eq!(asked.payload, [3, 1, 0, 0]);
        Ok(())
    })
}

#[test]
fn nine_coins_reduced_to_four_move_as_four_on_enter() -> TestResult {
    scenario(|| {
        let coins = entry(17, 9)?;
        let views = vec![
            bag(0, BAG_A, None, vec![coins])?,
            bag(1, BAG_B, None, Vec::new())?,
        ];
        let mut client = client([1920, 1080], views, true)?;
        client.drag(
            ("the coins", |app| cell(app, 0, 0)),
            ("the empty bag", |app| cell(app, 1, 0)),
        )?;
        client.wait("the split window with all nine coins", |app| {
            amount(app).as_deref() == Some("9")
        })?;
        for left in (4..9).rev() {
            client.click("one coin less", |app| {
                control(app, |control| matches!(control, Control::Count(_, -1)))
            })?;
            let left = left.to_string();
            client.wait("the reduced amount", |app| {
                amount(app).as_deref() == Some(left.as_str())
            })?;
        }
        while let Ok(command) = client.commands.try_recv() {
            assert!(
                client.outbox.fixture_item_move(&command).is_none(),
                "nothing moves before the amount is confirmed"
            );
        }
        enter(&mut client)?;
        assert_eq!(
            moved(&mut client)?,
            MoveRequest {
                source: coins.handle,
                destination: ItemMoveDestination::Container(BAG_B.try_into()?, None),
                count: Some(4),
            }
        );
        client.wait("the split window closed", |app| amount(app).is_none())
    })
}

#[test]
fn up_in_a_nested_bag_brings_the_backpack_back_in_the_same_window() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let inside = entry(9, 1)?;
            let nested = entry(BAG_A, 1)?;
            let mut client = client(
                size,
                vec![bag(0, BAG_A, Some(BACKPACK), vec![inside])?],
                false,
            )?;
            client.click("Up of the nested bag", |app| {
                control(app, |control| {
                    matches!(control, Control::Up { view: 0, .. })
                })
            })?;
            let asked = client.command("container view", |command| match command {
                PlayCommand::ContainerView(intent) => Some(intent),
                _ => None,
            })?;
            assert_eq!(asked, ContainerViewIntent::Up { view_id: 0 });
            // The server puts the parent into the window that asked.
            client
                .outbox
                .push(vec![SessionEvent::ContainerViews(AppliedDelta {
                    server_sequence: 2,
                    base_revision: 1,
                    new_revision: 2,
                    value: ContainerViews {
                        views: vec![bag(0, BACKPACK, None, vec![nested, entry(12, 1)?])?],
                    },
                })]);
            let backpack: ItemHandle = BACKPACK.try_into()?;
            client.wait("the backpack in the bag's window", |app| {
                let cells = cells(app, 0);
                cells.iter().all(|(_, slot)| {
                    slot.location
                        == Location::Container {
                            view: 0,
                            handle: backpack,
                        }
                }) && cells
                    .iter()
                    .filter_map(|(_, slot)| slot.item)
                    .map(|item| item.handle.get())
                    .eq([BAG_A, 12])
            })?;
            assert_eq!(
                client
                    .link()?
                    .container_panel()
                    .views
                    .map(|v| v.views.len()),
                Some(1)
            );
            assert!(
                control(&mut client.app, |control| matches!(
                    control,
                    Control::Up { .. }
                ))
                .is_none(),
                "the worn backpack has no parent to go up to"
            );
        }
        Ok(())
    })
}
