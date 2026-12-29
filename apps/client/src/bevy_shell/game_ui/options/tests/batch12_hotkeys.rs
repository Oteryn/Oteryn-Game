//! A text and an object the player gives a key on the hotkey page, over the whole client.
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, player_keys::button_captioned, scenario},
        game_ui::live_client_tests::Live,
    },
    combat_input::PlayCommand,
    play::PlayLink,
};
use bevy::prelude::*;
use oteryn_client_runtime::{
    container_tree::{ContainerView, ContainerViews},
    world_interaction::{Action, Command, Target},
};
use oteryn_session::{
    CharacterInventory, ItemEntry,
    test_support::wire::{
        DomainSnapshot,
        chat::{self, ChatIntent, ChatRoomSet, ChatSpeechMode},
    },
};

const PAGE: [&str; 2] = ["options.advanced", "options.page.CustomHotkeys"];
const TEXT: &str = "hail to all";
const BACKPACK: u64 = 50;
/// The item the player picks; the ones before it differ in the kind or only in the subtype.
const PICKED: u64 = 8;

/// The field below this label.
fn field_below(app: &mut App, label: &str) -> Option<Entity> {
    let world = app.world_mut();
    let (label, parent) = world
        .query::<(Entity, &Text, &ChildOf)>()
        .iter(world)
        .find_map(|(entity, text, parent)| {
            (text.0 == label).then_some((entity, parent.parent()))
        })?;
    let siblings = world.get::<Children>(parent)?;
    let at = siblings.iter().position(|child| child == label)?;
    siblings.iter().nth(at + 1)
}

fn press(client: &mut Client, caption: &str) -> TestResult {
    client.option_press(caption, |app| button_captioned(app, caption))
}

/// Gives the action on the page the key F9 and closes the window with OK.
fn save_as_f9(client: &mut Client) -> TestResult {
    client.option_type(
        "the key",
        |app| field_below(app, "Key chord (for example F9)"),
        "f9",
    )?;
    press(client, "Add / Save")?;
    client.option_reads("Binding updated")?;
    client.close_options()
}

/// The first command of the session is the text, so the hotkey page itself sends nothing.
#[test]
fn a_text_hotkey_with_automatic_sending_says_the_text_when_its_key_is_pressed() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let rooms = chat::encode_chat_rooms(ChatRoomSet::default());
            let mut live = Live::new(
                size,
                &[6, chat::CAPABILITY_CHAT_V1],
                &[DomainSnapshot {
                    domain_id: chat::STATE_DOMAIN_CHAT,
                    revision: 0,
                    snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
                    payload: &rooms,
                }],
            )?;
            live.client.wait("the chat", |app| {
                Live::play(app).is_some_and(|play| play.link.chat_panel().selected)
            })?;
            let client = &mut live.client;
            client.open_options(&PAGE)?;
            client.option_type("the text", |app| field_below(app, "Text macro"), TEXT)?;
            press(client, "Send automatically")?;
            client.option_reads("Action: Text | Send automatically: true")?;
            save_as_f9(client)?;

            client.press_chord("F9")?;
            let say = chat::encode_chat_intent(&ChatIntent::Say {
                mode: ChatSpeechMode::Say,
                text: TEXT.into(),
            })
            .map_err(|error| format!("{error:?}"))?;
            live.server
                .command(1, chat::COMMAND_TYPE_CHAT_INTENT, &say)?;
        }
        Ok(())
    })
}

#[test]
fn an_object_picked_from_the_backpack_is_the_one_its_key_uses() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                let item = |handle: u64, definition: u32, sub_type| -> TestResult<ItemEntry> {
                    Ok(ItemEntry {
                        appearance_id: 0,
                        handle: handle.try_into()?,
                        item_definition_ref: definition.try_into()?,
                        count: 1.try_into()?,
                        sub_type,
                    })
                };
                PlayLink::bevy_items_fixture(
                    outbox,
                    Some(CharacterInventory {
                        // The open container is this backpack, so its items are carried.
                        main_backpack: Some(item(BACKPACK, 44, 0)?),
                        entries: Vec::new(),
                        equipment: Vec::new(),
                    }),
                    Some(ContainerViews {
                        views: vec![ContainerView {
                            view_id: 0,
                            container_handle: BACKPACK.try_into()?,
                            parent_handle: None,
                            capacity: 8,
                            entries: vec![item(6, 42, 0)?, item(7, 43, 0)?, item(PICKED, 43, 5)?],
                            browse: None,
                        }],
                    }),
                    false,
                    true,
                );
                Ok(())
            })?;
            client.open_options(&PAGE)?;
            press(&mut client, "Choose carried object")?;
            press(&mut client, "43 : 5 × 1")?;
            client.option_reads("Object selected; Add / Save to assign")?;
            save_as_f9(&mut client)?;

            client.drain();
            client.press_chord("F9")?;
            let used = client.command("world context", |command| match command {
                PlayCommand::WorldContext(command) => Some(command),
                _ => None,
            })?;
            assert_eq!(
                used,
                Command {
                    target: Target::Item(PICKED.try_into()?),
                    action: Action::Use,
                    selection: None,
                }
            );
        }
        Ok(())
    })
}

/// OTClient's list tells what each key does, and a radio row changes the selected key at once.
#[test]
fn a_radio_row_changes_the_selected_hotkey_at_once() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            client.open_options(&PAGE)?;
            client.option_type("the text", |app| field_below(app, "Text macro"), TEXT)?;
            client.option_type(
                "the key",
                |app| field_below(app, "Key chord (for example F9)"),
                "f9",
            )?;
            press(&mut client, "Add / Save")?;
            press(&mut client, "F9: hail to all")?;
            // No object is chosen, so there is nothing to use on the target.
            press(&mut client, "Use on target")?;
            client.option_reads("Choose an object that can be used this way first")?;
            press(&mut client, "Attack next battle target")?;
            client.option_reads("F9: Attack next battle target")?;
        }
        Ok(())
    })
}
