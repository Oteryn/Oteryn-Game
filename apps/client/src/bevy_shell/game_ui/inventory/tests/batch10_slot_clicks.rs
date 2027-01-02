//! Shift clicks on items and a second bag window, as the player does them in the whole client.
use super::*;
use crate::{
    bevy_shell::click_harness::{
        Client, SIZES, TestResult, player_keys::button_captioned, scenario,
    },
    combat_input::PlayCommand,
    play::MouseScheme,
};
use bevy::input::{ButtonState, keyboard::Key};
use oteryn_client_runtime::{
    container_tree::{ContainerView, ContainerViews},
    world_interaction::{Action, Command, Target},
};
use oteryn_session::{container_tree::ContainerViewIntent, item_movement::EquippedItem};

const OPEN_BAG: u64 = 50;
/// The item the player clicks in the open bag; another one lies before it.
const INNER: u64 = 8;
const HELMET: u64 = 20;
const WEAPON: u64 = 21;

fn bag(view_id: u8, handle: u64, entries: Vec<ItemEntry>) -> TestResult<ContainerView> {
    Ok(ContainerView {
        view_id,
        container_handle: handle.try_into()?,
        parent_handle: None,
        capacity: 4,
        entries,
        browse: None,
    })
}

/// A worn helmet and weapon and one open bag with two items.
fn client(size: [u32; 2], scheme: MouseScheme) -> TestResult<Client> {
    Client::new(size, move |owner, outbox| {
        let preferences = &mut owner.settings.preferences;
        // The sidebar needs the height for the bags.
        preferences
            .visible_panels
            .retain(|panel| panel != "battle" && panel != "minimap");
        preferences.controls.scheme = scheme;
        PlayLink::bevy_items_fixture(
            outbox,
            Some(CharacterInventory {
                main_backpack: None,
                entries: Vec::new(),
                equipment: vec![
                    EquippedItem {
                        slot: EquipmentSlot::Head,
                        item: entry(HELMET, 1)?,
                    },
                    EquippedItem {
                        slot: EquipmentSlot::LeftHand,
                        item: entry(WEAPON, 1)?,
                    },
                ],
            }),
            Some(ContainerViews {
                views: vec![bag(0, OPEN_BAG, vec![entry(7, 1)?, entry(INNER, 1)?])?],
            }),
            false,
            true,
        );
        Ok(())
    })
}

/// The slot that shows the item.
fn holding(app: &mut App, handle: u64) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Slot)>()
        .iter(world)
        .find_map(|(entity, slot)| {
            slot.item
                .is_some_and(|item| item.handle.get() == handle)
                .then_some(entity)
        })
}

/// The items one bag window shows, or none while the window is closed.
fn contents(app: &mut App, view_id: u8) -> Option<Vec<u64>> {
    let world = app.world_mut();
    let slots: Vec<Slot> = world
        .query::<&Slot>()
        .iter(world)
        .filter(|slot| matches!(slot.location, Location::Container { view, .. } if view == view_id))
        .copied()
        .collect();
    let mut items: Vec<u64> = slots
        .iter()
        .filter_map(|slot| slot.item)
        .map(|item| item.handle.get())
        .collect();
    items.sort_unstable();
    (!slots.is_empty()).then_some(items)
}

/// OTClient's `processMouseAction` looks at the item for Shift with either button.
#[test]
fn shift_click_looks_at_the_item_in_a_bag_and_in_an_equipment_slot() -> TestResult {
    scenario(|| {
        for size in SIZES {
            for (scheme, handle, right) in [
                (MouseScheme::Regular, INNER, false),
                (MouseScheme::Regular, WEAPON, true),
                (MouseScheme::Classic, INNER, false),
                (MouseScheme::LeftSmart, WEAPON, false),
            ] {
                let mut client = client(size, scheme)?;
                client.drain();
                client.key(KeyCode::ShiftLeft, Key::Shift, ButtonState::Pressed)?;
                if right {
                    client.player_right_click("the item", |app| holding(app, handle))?;
                } else {
                    client.click("the item", |app| holding(app, handle))?;
                }
                client.key(KeyCode::ShiftLeft, Key::Shift, ButtonState::Released)?;
                let asked = client.command("world context", |command| match command {
                    PlayCommand::WorldContext(command) => Some(command),
                    _ => None,
                })?;
                assert_eq!(
                    asked,
                    Command {
                        target: Target::Item(handle.try_into()?),
                        action: Action::Look,
                        selection: None,
                    },
                    "{scheme:?}, right button: {right}"
                );
                assert!(
                    button_captioned(&mut client.app, "Look").is_none(),
                    "{scheme:?}: the item menu opened"
                );
            }
        }
        Ok(())
    })
}

/// OTClient's `processMouseAction` uses the item for Ctrl with either button, as its menu
/// says with "Use (Ctrl)". With `smartLeftClick` the item menu opens instead.
#[test]
fn ctrl_click_uses_the_item_and_with_left_smart_opens_its_menu() -> TestResult {
    scenario(|| {
        for size in SIZES {
            for (scheme, handle, right) in [
                (MouseScheme::Regular, INNER, false),
                (MouseScheme::Regular, WEAPON, true),
                (MouseScheme::LeftSmart, INNER, false),
                (MouseScheme::LeftSmart, WEAPON, true),
            ] {
                let mut client = client(size, scheme)?;
                client.drain();
                client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Pressed)?;
                if right {
                    client.player_right_click("the item", |app| holding(app, handle))?;
                } else {
                    client.click("the item", |app| holding(app, handle))?;
                }
                client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Released)?;
                if scheme == MouseScheme::LeftSmart {
                    client.shown("the item menu", |app| button_captioned(app, "Look"))?;
                    while let Ok(command) = client.commands.try_recv() {
                        assert!(
                            !matches!(command, PlayCommand::WorldContext(_)),
                            "the click also sent {command:?}"
                        );
                    }
                    continue;
                }
                let asked = client.command("world context", |command| match command {
                    PlayCommand::WorldContext(command) => Some(command),
                    _ => None,
                })?;
                assert_eq!(
                    asked,
                    Command {
                        target: Target::Item(handle.try_into()?),
                        action: Action::Use,
                        selection: None,
                    },
                    "{scheme:?}, right button: {right}"
                );
                assert!(
                    button_captioned(&mut client.app, "Look").is_none(),
                    "{scheme:?}: the item menu opened"
                );
            }
        }
        Ok(())
    })
}

#[test]
fn open_in_new_window_keeps_the_first_bag_window() -> TestResult {
    scenario(|| {
        // Two bag windows and the equipment need the taller window.
        let mut client = client([1920, 1080], MouseScheme::Regular)?;
        client.drain();
        client.player_right_click("the bag in the bag", |app| holding(app, INNER))?;
        client.click("Open in New Window", |app| {
            button_captioned(app, "Open in New Window")
        })?;
        let intent = client.command("container", |command| match command {
            PlayCommand::ContainerView(intent) => Some(intent),
            _ => None,
        })?;
        assert_eq!(
            intent,
            ContainerViewIntent::Open {
                handle: INNER.try_into()?,
                replace_view: None,
            }
        );
        // The server opens the bag in a view of its own.
        client
            .outbox
            .push(vec![SessionEvent::ContainerViews(AppliedDelta {
                server_sequence: 2,
                base_revision: 1,
                new_revision: 2,
                value: ContainerViews {
                    views: vec![
                        bag(0, OPEN_BAG, vec![entry(7, 1)?, entry(INNER, 1)?])?,
                        bag(1, INNER, vec![entry(30, 1)?])?,
                    ],
                },
            })]);
        client.wait("the second bag window", |app| {
            contents(app, 1) == Some(vec![30])
        })?;
        assert_eq!(
            contents(&mut client.app, 0),
            Some(vec![7, INNER]),
            "the first window was replaced"
        );
        client.shown("the item in the first window", |app| holding(app, 7))?;
        client.shown("the item in the second window", |app| holding(app, 30))?;
        Ok(())
    })
}

/// The appearance that the client under test takes for a container.
fn as_container(client: &mut Client) -> TestResult {
    let look = entry(INNER, 1)?.appearance_id;
    client
        .app
        .world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view
        .fixture_container(look);
    client.drain();
    Ok(())
}

fn context(client: &mut Client) -> TestResult<Action> {
    client.command("world context", |command| match command {
        PlayCommand::WorldContext(command) => Some(command.action),
        _ => None,
    })
}

/// `gameinterface.lua:1252,1499`: Ctrl+Shift+click opens the container in a window of its own.
#[test]
fn control_shift_click_opens_the_bag_in_a_new_window() -> TestResult {
    scenario(|| {
        for scheme in [
            MouseScheme::Regular,
            MouseScheme::Classic,
            MouseScheme::LeftSmart,
        ] {
            let mut client = client(SIZES[1], scheme)?;
            as_container(&mut client)?;
            client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Pressed)?;
            client.key(KeyCode::ShiftLeft, Key::Shift, ButtonState::Pressed)?;
            client.click("the bag in the bag", |app| holding(app, INNER))?;
            let intent = client.command("container", |command| match command {
                PlayCommand::ContainerView(intent) => Some(intent),
                _ => None,
            })?;
            assert_eq!(
                intent,
                ContainerViewIntent::Open {
                    handle: INNER.try_into()?,
                    replace_view: None,
                },
                "{scheme:?}"
            );
        }
        Ok(())
    })
}

/// `uiitem.lua:165`: both buttons look at the item once, and the second release does nothing.
#[test]
fn both_buttons_of_classic_look_at_an_item_once() -> TestResult {
    scenario(|| {
        for right_first in [false, true] {
            let mut client = client(SIZES[1], MouseScheme::Classic)?;
            client.drain();
            client.hold_left_past_right("the item", |app| holding(app, INNER), right_first)?;
            client.release_left()?;
            assert_eq!(context(&mut client)?, Action::Look);
            // Only one look: the next command is the use of the next plain right click, which
            // goes out at once like every action.
            client.player_right_click("the item", |app| holding(app, INNER))?;
            assert_eq!(context(&mut client)?, Action::Use);
            assert_eq!(client.link()?.queued_actions(), 0);
        }
        Ok(())
    })
}

/// `gameinterface.lua:1274`: with looting on the right click, Shift opens and uses instead.
#[test]
fn classic_shift_right_click_uses_the_item_while_the_right_click_loots() -> TestResult {
    scenario(|| {
        for (loot, wanted) in [(1, Action::Use), (2, Action::Look), (3, Action::Look)] {
            let mut client = client(SIZES[1], MouseScheme::Classic)?;
            client
                .app
                .world_mut()
                .non_send_mut::<HostOwner>()
                .settings
                .preferences
                .gameplay
                .loot_click = loot;
            client.drain();
            client.key(KeyCode::ShiftLeft, Key::Shift, ButtonState::Pressed)?;
            client.player_right_click("the item", |app| holding(app, INNER))?;
            assert_eq!(context(&mut client)?, wanted, "loot click {loot}");
        }
        assert_eq!(
            crate::play::ReferencePreferences::default()
                .gameplay
                .loot_click,
            1,
            "OTClient loots with the right click by default"
        );
        Ok(())
    })
}

/// OTClient has no double click on an item.
#[test]
fn a_regular_double_click_on_an_item_does_nothing() -> TestResult {
    scenario(|| {
        let mut client = client(SIZES[1], MouseScheme::Regular)?;
        client.drain();
        for _ in 0..2 {
            client.click("the item", |app| holding(app, INNER))?;
        }
        for _ in 0..3 {
            client.app.update();
        }
        while let Ok(command) = client.commands.try_recv() {
            assert!(
                !matches!(
                    command,
                    PlayCommand::WorldContext(_) | PlayCommand::ContainerView(_)
                ),
                "the double click sent {command:?}"
            );
        }
        Ok(())
    })
}
