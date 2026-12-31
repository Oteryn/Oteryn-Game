//! A letter read, written and saved in the whole client on a real session.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::Live,
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    text::EditableText,
};
use oteryn_client_runtime::container_tree::{ContainerView, ContainerViews};
use oteryn_session::{
    item_inscription::{COMMAND_TYPE_ITEM_INSCRIPTION_READ, LegacyReply, Request},
    property_services::mail::{COMMAND_TYPE_MAIL, MailIntent, encode_intent},
    test_support::wire::{
        DomainSnapshot,
        container_tree::{self, STATE_DOMAIN_CONTAINER_VIEWS},
        item_view,
    },
};

/// Item views, moves, worn items, container windows, mail and the reading of a text.
const CAPABILITIES: [u32; 6] = [4, 6, 12, 14, 115, 511];
const LETTER: u64 = 101;
const OLD: &str = "Dear Knight,\nold news";
const LINES: [&str; 2] = ["Dear Ally,", "see you in Thais"];

/// The client with an open container that holds only the letter.
fn join(size: [u32; 2]) -> TestResult<Live> {
    let inventory =
        item_view::encode_character_inventory(&item_view::CharacterInventory::default())
            .map_err(|error| format!("{error:?}"))?;
    let corpse = item_view::encode_open_container(&item_view::OpenContainer::default())
        .map_err(|error| format!("{error:?}"))?;
    let views = container_tree::encode_container_views(&ContainerViews {
        views: vec![ContainerView {
            view_id: 4,
            container_handle: 100.try_into()?,
            parent_handle: None,
            capacity: 20,
            entries: vec![entry(LETTER, 1)?],
            browse: None,
        }],
    })
    .map_err(|error| format!("{error:?}"))?;
    let domains = [
        (item_view::STATE_DOMAIN_CHARACTER_INVENTORY, &inventory),
        (item_view::STATE_DOMAIN_OPEN_CONTAINER, &corpse),
        (STATE_DOMAIN_CONTAINER_VIEWS, &views),
    ]
    .map(|(domain_id, payload)| DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type: 1,
        payload,
    });
    Live::new(size, &CAPABILITIES, &domains)
}

/// The cell that shows the letter.
fn letter(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Slot)>()
        .iter(world)
        .find(|(_, slot)| slot.item.is_some_and(|item| item.handle.get() == LETTER))
        .map(|(entity, _)| entity)
}

/// The field below the caption of the text.
fn text_field(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    let caption = world
        .query::<(Entity, &Text)>()
        .iter(world)
        .find_map(|(entity, text)| {
            (text.0 == "Text (include recipient address for mail)").then_some(entity)
        })?;
    let parts = world.get::<Children>(world.get::<ChildOf>(caption)?.parent())?;
    let mut below = parts.iter().skip_while(|part| *part != caption).skip(1);
    below
        .next()
        .filter(|field| world.get::<EditableText>(*field).is_some())
}

fn written(app: &mut App) -> Option<String> {
    let field = text_field(app)?;
    let field = app.world().get::<EditableText>(field)?;
    Some(field.value().to_string())
}

/// `game_textwindow/textwindow.lua`: the window shows the item's text, takes several lines, and
/// Ok sends the text as it stands to that item.
#[test]
fn a_letter_of_two_lines_is_read_and_written_back_to_the_same_item() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = join(size)?;
            live.client.scroll_sidebar_to("the letter", letter)?;
            live.client.player_right_click("the letter", letter)?;
            live.client
                .click("Write ...", |app| button_captioned(app, "Write ..."))?;
            let request = Request {
                item_handle: LETTER,
            };
            live.server.command(
                1,
                COMMAND_TYPE_ITEM_INSCRIPTION_READ,
                &request.encode().ok_or("request")?,
            )?;
            let reply = LegacyReply {
                text: OLD.into(),
                max_length: 1999,
                writable: true,
            };
            live.server.accept(1, &reply.encode().ok_or("reply")?)?;
            live.client.wait("the old text in both its lines", |app| {
                written(app).as_deref() == Some(OLD)
            })?;

            live.client.option_type("the text", text_field, LINES[0])?;
            live.client
                .key(KeyCode::Enter, Key::Enter, ButtonState::Pressed)?;
            live.client
                .key(KeyCode::Enter, Key::Enter, ButtonState::Released)?;
            for letter in LINES[1].chars() {
                let mut bytes = [0; 4];
                live.client
                    .type_text(&[(KeyCode::KeyX, &*letter.encode_utf8(&mut bytes))])?;
            }
            let text = LINES.join("\n");
            live.client.wait("the second line below the first", |app| {
                written(app).as_deref() == Some(text.as_str())
            })?;
            live.client
                .click("Write", |app| button_captioned(app, "Write"))?;
            live.client.app.update();
            let intent = encode_intent(&MailIntent::WriteText {
                item_handle: LETTER,
                text,
            })
            .map_err(|error| format!("{error:?}"))?;
            live.server.command(2, COMMAND_TYPE_MAIL.into(), &intent)?;
            live.server.accept(2, &[2])?;
            live.client.option_reads("Item text saved")?;
        }
        Ok(())
    })
}

/// OTClient opens the text window with the text of the server, so nothing typed can be lost.
#[test]
fn a_letter_takes_no_keys_until_its_text_arrives() -> TestResult {
    scenario(|| {
        let mut live = join(SIZES[0])?;
        live.client.scroll_sidebar_to("the letter", letter)?;
        live.client.player_right_click("the letter", letter)?;
        live.client
            .click("Write ...", |app| button_captioned(app, "Write ..."))?;
        let request = Request {
            item_handle: LETTER,
        };
        live.server.command(
            1,
            COMMAND_TYPE_ITEM_INSCRIPTION_READ,
            &request.encode().ok_or("request")?,
        )?;
        let (_, place) = live.client.shown("the text", text_field)?;
        live.client.player_click_at(place.center().round())?;
        live.client.type_text(&[(KeyCode::KeyX, "x")])?;
        live.client.app.update();
        assert_eq!(written(&mut live.client.app).as_deref(), Some(""));
        // An item without a text rebuilds nothing; the same field takes the keys now.
        let reply = LegacyReply {
            text: String::new(),
            max_length: 1999,
            writable: true,
        };
        live.server.accept(1, &reply.encode().ok_or("reply")?)?;
        live.client.option_type("the text", text_field, LINES[0])?;
        live.client.wait("the typed line", |app| {
            written(app).as_deref() == Some(LINES[0])
        })?;
        Ok(())
    })
}
