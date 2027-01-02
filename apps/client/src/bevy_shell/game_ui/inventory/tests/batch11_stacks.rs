//! A stack moved whole without the amount window: with Ctrl, or by the option.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, scenario};
use crate::bevy_shell::game_ui::inventory::amount::Field;
use bevy::input::{ButtonState, keyboard::Key};
use oteryn_client_runtime::container_tree::{ContainerView, ContainerViews};
use oteryn_session::item_movement::MoveRequest;

const COINS: u64 = 17;
const BAG: u64 = 51;

/// Nine coins in one bag, and an empty bag; the server lets the client split stacks.
fn client() -> TestResult<Client> {
    let bag = |view_id, handle: u64, entries| -> TestResult<ContainerView> {
        Ok(ContainerView {
            view_id,
            container_handle: handle.try_into()?,
            parent_handle: None,
            capacity: 4,
            entries,
            browse: None,
        })
    };
    let views = vec![
        bag(0, 50, vec![entry(COINS, 9)?])?,
        bag(1, BAG, Vec::new())?,
    ];
    // Two bag windows and the equipment need the taller window.
    Client::new(SIZES[1], move |owner, outbox| {
        owner
            .settings
            .preferences
            .visible_panels
            .retain(|panel| panel != "battle" && panel != "minimap");
        PlayLink::bevy_items_fixture(
            outbox,
            Some(CharacterInventory::default()),
            Some(ContainerViews { views }),
            true,
            true,
        );
        Ok(())
    })
}

/// The first cell of the bag.
fn cell(app: &mut App, wanted: u8) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Slot, &bevy::ui::UiGlobalTransform)>()
        .iter(world)
        .filter(|(_, slot, _)| {
            matches!(slot.location, Location::Container { view, .. } if view == wanted)
        })
        .min_by(|(_, _, a), (_, _, b)| {
            let (a, b) = (a.translation, b.translation);
            a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x))
        })
        .map(|(entity, ..)| entity)
}

fn asks_for_an_amount(app: &mut App) -> bool {
    let world = app.world_mut();
    world
        .query_filtered::<(), With<Field>>()
        .iter(world)
        .next()
        .is_some()
}

fn drag(client: &mut Client, ctrl: bool) -> TestResult {
    client.drain();
    if ctrl {
        client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Pressed)?;
    }
    client.drag(
        ("the coins", |app| cell(app, 0)),
        ("the empty bag", |app| cell(app, 1)),
    )?;
    if ctrl {
        client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Released)?;
    }
    Ok(())
}

/// The coins leave as one stack: a request without a count moves all of it.
fn moves_whole(client: &mut Client) -> TestResult {
    let outbox = client.outbox.clone();
    let request = client.command("item move", |command| outbox.fixture_item_move(&command))?;
    assert_eq!(
        request,
        MoveRequest {
            source: COINS.try_into()?,
            destination: ItemMoveDestination::Container(BAG.try_into()?, None),
            count: None,
        }
    );
    client.app.update();
    assert!(!asks_for_an_amount(&mut client.app));
    Ok(())
}

/// `gameinterface.lua`, `moveStackableItem`: Ctrl turns the `moveStack` option around.
#[test]
fn ctrl_or_the_option_moves_the_whole_stack_and_both_ask_for_the_amount() -> TestResult {
    scenario(|| {
        let mut plain = client()?;
        drag(&mut plain, true)?;
        moves_whole(&mut plain)?;

        let mut plain = client()?;
        drag(&mut plain, false)?;
        plain.wait("the amount window", asks_for_an_amount)?;

        for ctrl in [false, true] {
            let mut chosen = client()?;
            chosen.open_options(&["options.advanced", "controls.move_whole_stack"])?;
            chosen.close_options()?;
            drag(&mut chosen, ctrl)?;
            if ctrl {
                chosen.wait("the amount window", asks_for_an_amount)?;
            } else {
                moves_whole(&mut chosen)?;
            }
        }
        Ok(())
    })
}

/// The slider of the amount window.
fn slider(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Name)>()
        .iter(world)
        .find_map(|(entity, name)| (name.as_str() == "inventory.amount-slider").then_some(entity))
}

fn typed(app: &mut App) -> Option<String> {
    let world = app.world_mut();
    world
        .query_filtered::<&bevy::text::EditableText, With<Field>>()
        .iter(world)
        .next()
        .map(|text| text.value().to_string())
}

/// `handleItemInteraction` in `gameinterface.lua`: the window starts at the whole stack, the
/// arrows change it by one, the page keys by ten, and the slider by the pointer.
#[test]
fn the_amount_window_answers_the_arrows_the_page_keys_and_the_slider() -> TestResult {
    scenario(|| {
        let mut client = client()?;
        drag(&mut client, false)?;
        client.wait("the amount window", asks_for_an_amount)?;
        assert_eq!(typed(&mut client.app).as_deref(), Some("9"));
        for (code, key, amount) in [
            (KeyCode::ArrowDown, Key::ArrowDown, "8"),
            (KeyCode::ArrowLeft, Key::ArrowLeft, "7"),
            (KeyCode::ArrowUp, Key::ArrowUp, "8"),
            (KeyCode::ArrowRight, Key::ArrowRight, "9"),
            (KeyCode::PageDown, Key::PageDown, "1"),
            (KeyCode::PageUp, Key::PageUp, "9"),
        ] {
            client.key(code, key.clone(), ButtonState::Pressed)?;
            client.key(code, key, ButtonState::Released)?;
            client.app.update();
            assert_eq!(typed(&mut client.app).as_deref(), Some(amount), "{code:?}");
        }
        // A click in the middle of the bar takes the middle of the range.
        client.click("the slider", slider)?;
        client.app.update();
        let chosen: u32 = typed(&mut client.app).ok_or("no amount")?.parse()?;
        assert!((4..=6).contains(&chosen), "{chosen}");
        // The field has the focus again, so Enter sends the chosen amount.
        client.key(KeyCode::Enter, Key::Enter, ButtonState::Pressed)?;
        let outbox = client.outbox.clone();
        let request = client.command("item move", |command| outbox.fixture_item_move(&command))?;
        assert_eq!(request.count, Some(chosen));
        Ok(())
    })
}

/// `gameinterface.lua`, `handleItemInteraction`: the keys that change the amount.
#[test]
fn the_arrow_and_page_keys_change_the_amount_to_move() -> TestResult {
    scenario(|| {
        let mut client = client()?;
        drag(&mut client, false)?;
        client.wait("the amount window", asks_for_an_amount)?;
        for (code, key, amount) in [
            (KeyCode::ArrowUp, Key::ArrowUp, "9"),
            (KeyCode::ArrowDown, Key::ArrowDown, "8"),
            (KeyCode::ArrowLeft, Key::ArrowLeft, "7"),
            (KeyCode::ArrowRight, Key::ArrowRight, "8"),
            (KeyCode::PageDown, Key::PageDown, "1"),
            (KeyCode::ArrowUp, Key::ArrowUp, "2"),
            (KeyCode::PageUp, Key::PageUp, "9"),
            (KeyCode::PageDown, Key::PageDown, "1"),
            (KeyCode::ArrowRight, Key::ArrowRight, "2"),
        ] {
            client.key(code, key.clone(), ButtonState::Pressed)?;
            client.key(code, key, ButtonState::Released)?;
            client.app.update();
            let world = client.app.world_mut();
            let shown = world
                .query_filtered::<&bevy::text::EditableText, With<Field>>()
                .iter(world)
                .next()
                .map(|editor| editor.value().to_string())
                .ok_or("the amount window closed")?;
            assert_eq!(shown, amount, "{code:?}");
        }
        client.key(KeyCode::Enter, Key::Enter, ButtonState::Pressed)?;
        let outbox = client.outbox.clone();
        let request = client.command("item move", |command| outbox.fixture_item_move(&command))?;
        assert_eq!(request.count, Some(2));
        Ok(())
    })
}
