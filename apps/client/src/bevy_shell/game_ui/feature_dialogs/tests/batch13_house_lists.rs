//! The guest and door lists of a house, edited with the keyboard and the pointer in the whole
//! client.
use super::super::houses::Field;
use crate::{
    bevy_shell::click_harness::{
        Client, SIZES, TestResult, player_keys::button_captioned, scenario,
    },
    play::Outbox,
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    input_focus::InputFocus,
    prelude::*,
    text::EditableText,
    ui::UiGlobalTransform,
    ui_widgets::{ScrollArea, Scrollbar, ScrollbarThumb},
};
use oteryn_protocol_oteryn::house::{HouseAction, HouseIntent, decode_house_intent};

/// The world and the house of `bevy_house_list_fixture`, whose lists have revision 7.
const WORLD: [u8; 16] = [1, 1, 1, 1, 1, 1, 0x71, 1, 0x81, 1, 1, 1, 1, 1, 1, 1];
const HOUSE: &str = "oteryn:house.test";
const REVISION: u64 = 7;
const MEMBERS: [&str; 2] = [
    "01010101-0101-7101-8101-010101010101",
    "02020202-0202-7202-8202-020202020202",
];
const MEMBER_IDS: [[u8; 16]; 2] = [
    [1, 1, 1, 1, 1, 1, 0x71, 1, 0x81, 1, 1, 1, 1, 1, 1, 1],
    [2, 2, 2, 2, 2, 2, 0x72, 2, 0x82, 2, 2, 2, 2, 2, 2, 2],
];
const LIST: usize = 4;
const DOOR: usize = 5;
const CONFIRM: usize = 6;

fn field(app: &mut App, wanted: usize) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field)>()
        .iter(world)
        .find_map(|(entity, field)| (field.0 == wanted).then_some(entity))
}

/// The house window, opened with its shortcut.
fn house_window(size: [u32; 2]) -> TestResult<Client> {
    let mut client = Client::new(size, |owner, _: &Outbox| {
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .bevy_house_list_fixture();
        Ok(())
    })?;
    let held = [
        (KeyCode::ControlLeft, Key::Control),
        (KeyCode::ShiftLeft, Key::Shift),
    ];
    for (code, key) in held.clone() {
        client.key(code, key, ButtonState::Pressed)?;
    }
    client.type_text(&[(KeyCode::KeyH, "H")])?;
    for (code, key) in held {
        client.key(code, key, ButtonState::Released)?;
    }
    client.wait("the house window", |app| field(app, LIST).is_some())?;
    client.drain();
    Ok(client)
}

/// Types both members into the list, one per line.
fn type_members(client: &mut Client) -> TestResult {
    client.option_type("the member list", |app| field(app, LIST), MEMBERS[0])?;
    client.key(KeyCode::Enter, Key::Enter, ButtonState::Pressed)?;
    client.key(KeyCode::Enter, Key::Enter, ButtonState::Released)?;
    for letter in MEMBERS[1].chars() {
        let mut bytes = [0; 4];
        client.type_text(&[(KeyCode::KeyX, &*letter.encode_utf8(&mut bytes))])?;
    }
    let text = MEMBERS.join("\n");
    client.wait("both members on their own lines", |app| {
        field(app, LIST)
            .and_then(|field| app.world().get::<EditableText>(field))
            .is_some_and(|field| field.value().to_string() == text)
    })
}

/// Confirms, clicks the button and returns what the client asks the server to change.
fn save(client: &mut Client, caption: &str) -> TestResult<HouseAction> {
    client.option_type("the confirmation", |app| field(app, CONFIRM), "CONFIRM")?;
    client.option_press(caption, |app| button_captioned(app, caption))?;
    let outbox = client.outbox.clone();
    let command = client.command(caption, |command| outbox.fixture_feature_command(command))?;
    assert_eq!((command.capability, command.kind), (49, 56));
    let HouseIntent {
        world,
        house,
        action,
    } = decode_house_intent(&command.payload).map_err(|error| format!("{error:?}"))?;
    assert_eq!((world, house.as_str()), (WORLD, HOUSE));
    Ok(action)
}

/// `game_textwindow`, the house list window: every line is one entry of the list that OK sends.
#[test]
fn the_guest_list_is_saved_with_one_member_per_line() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = house_window(size)?;
            type_members(&mut client)?;
            assert_eq!(
                save(&mut client, "Save guests")?,
                HouseAction::Acl {
                    subowners: false,
                    revision: REVISION,
                    members: MEMBER_IDS.to_vec(),
                },
                "{size:?}"
            );
        }
        Ok(())
    })
}

#[test]
fn the_door_list_is_saved_for_the_door_that_was_named() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = house_window(size)?;
            type_members(&mut client)?;
            client.option_type("the door", |app| field(app, DOOR), "101 110 7")?;
            assert_eq!(
                save(&mut client, "Save door members")?,
                HouseAction::Door {
                    x: 101,
                    y: 110,
                    floor: 7,
                    revision: REVISION,
                    members: MEMBER_IDS.to_vec(),
                    guild_selectors: None,
                    ordered: false,
                },
                "{size:?}"
            );
        }
        Ok(())
    })
}

/// The scroll area with the fields.
fn area(app: &mut App) -> Option<Entity> {
    let mut entity = field(app, CONFIRM)?;
    let world = app.world();
    while world.get::<ScrollArea>(entity).is_none() {
        entity = world.get::<ChildOf>(entity)?.parent();
    }
    Some(entity)
}

/// The scrollbar beside the fields.
fn bar(app: &mut App) -> Option<Entity> {
    let area = area(app)?;
    let world = app.world_mut();
    world
        .query::<(Entity, &Scrollbar)>()
        .iter(world)
        .find_map(|(entity, bar)| (bar.target == area).then_some(entity))
}

fn thumb(app: &mut App) -> Option<Entity> {
    let bar = bar(app)?;
    let world = app.world();
    let mut parts = world.get::<Children>(bar)?.iter();
    parts.find(|part| world.get::<ScrollbarThumb>(*part).is_some())
}

/// The arrow below the scrollbar.
fn lower_arrow(app: &mut App) -> Option<Entity> {
    let bar = bar(app)?;
    let world = app.world();
    let frame = world.get::<ChildOf>(bar)?.parent();
    let mut parts = world.get::<Children>(frame)?.iter();
    parts.find(|part| {
        world
            .get::<Name>(*part)
            .is_some_and(|name| name.as_str() == "Scroll down")
    })
}

fn rows(app: &App, entity: Entity) -> TestResult<Rect> {
    let world = app.world();
    let node = world.get::<ComputedNode>(entity).ok_or("node")?;
    let at = world.get::<UiGlobalTransform>(entity).ok_or("place")?;
    Ok(Rect::from_center_size(at.translation, node.size()))
}

/// `UIScrollBar`: the slider follows the pointer, and at the end of its way the last row shows.
#[test]
fn the_scrollbar_dragged_to_its_end_brings_the_last_field_under_the_pointer() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = house_window(size)?;
            client.shown("the scrollbar", thumb)?;
            let last = field(&mut client.app, CONFIRM).ok_or("the last field")?;
            let page = area(&mut client.app).ok_or("the page")?;
            let (before, page) = (rows(&client.app, last)?, rows(&client.app, page)?);
            assert!(
                before.center().y > page.max.y,
                "{size:?}: the last field is in view before the drag: {before:?} in {page:?}"
            );

            client.drag(("the slider", thumb), ("the lower arrow", lower_arrow))?;
            // No wheel turns here: the click needs the field in view.
            client.click("the last field", |app| field(app, CONFIRM))?;
            client.wait("the focus in the last field", |app| {
                app.world().resource::<InputFocus>().get() == Some(last)
            })?;
        }
        Ok(())
    })
}
