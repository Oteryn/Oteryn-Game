//! A parcel addressed and posted in the whole client on a real session.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::{
        live_client_tests::{Live, texts},
        parts::Cell,
    },
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    text::EditableText,
};
use oteryn_client_runtime::container_tree::{ContainerView, ContainerViews};
use oteryn_session::{
    ActorPosition,
    item_inscription::{COMMAND_TYPE_ITEM_INSCRIPTION_READ, LegacyReply, Request},
    property_services::mail::{COMMAND_TYPE_MAIL, MailIntent, encode_intent},
    test_support::wire::{
        CommandStatus, DomainSnapshot,
        container_tree::{self, STATE_DOMAIN_CONTAINER_VIEWS},
        item_view,
    },
    world_map::{MapDefinition, MapItem, MapOrigin, MapTile, MapViewHeader, WorldMapViewSnapshot},
};

/// Item views, moves, worn items, container windows, mail and the reading of a text.
const CAPABILITIES: [u32; 6] = [4, 6, 12, 14, 115, 511];
const FIRST_PARCEL: u64 = 101;
const LABEL: u64 = 102;
const SECOND_PARCEL: u64 = 103;
const MAILBOX: u64 = 9001;
const TEXT: &str = "Text (include recipient address for mail)";

fn fault(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

/// An item whose definition has the number of its handle, so that every row reads differently.
fn thing(handle: u64) -> TestResult<ItemEntry> {
    Ok(ItemEntry {
        item_definition_ref: u32::try_from(handle)?.try_into()?,
        ..entry(handle, 1)?
    })
}

/// The client with an open container that holds two parcels and the label between them, and a
/// mailbox beside the character.
fn join(size: [u32; 2]) -> TestResult<Live> {
    let inventory =
        item_view::encode_character_inventory(&item_view::CharacterInventory::default())
            .map_err(fault)?;
    let corpse =
        item_view::encode_open_container(&item_view::OpenContainer::default()).map_err(fault)?;
    let views = container_tree::encode_container_views(&ContainerViews {
        views: vec![ContainerView {
            view_id: 4,
            container_handle: 100.try_into()?,
            parent_handle: None,
            capacity: 20,
            entries: vec![thing(FIRST_PARCEL)?, thing(LABEL)?, thing(SECOND_PARCEL)?],
            browse: None,
        }],
    })
    .map_err(fault)?;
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
    let mut live = Live::new(size, &CAPABILITIES, &domains)?;
    // The place of the join is that of `Server::admit`.
    let origin = ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let map = WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [17; 32],
            bundle_digest: [2; 32],
            reset_epoch: 1,
            origin,
            first_visible_floor: 7,
        },
        tiles: vec![MapTile {
            position: ActorPosition { x: 101, ..origin },
            items: vec![MapItem {
                definition: MapDefinition::Item(u32::try_from(MAILBOX)?.try_into()?),
                count: 1,
                sub_type: 0,
                origin: MapOrigin::Handle(MAILBOX.try_into()?),
                appearance_id: 0,
            }],
            more: false,
            ground_speed: 0,
        }],
    };
    let mut owner = live.client.app.world_mut().non_send_mut::<HostOwner>();
    let play = owner.play.as_mut().ok_or("play")?;
    play.view.set_live_map(&map).map_err(fault)?;
    Ok(live)
}

/// The writing window's row of this item. The mailbox is also an object that can be written on;
/// its row in the list of mailboxes is the one without the carried items around it.
fn row(app: &mut App, handle: u64) -> Option<Entity> {
    let world = app.world_mut();
    let cells: Vec<(Entity, Entity)> = world
        .query::<(Entity, &Cell)>()
        .iter(world)
        .map(|(entity, cell)| (entity, cell.list()))
        .collect();
    let reads = |cell: Entity, handle: u64| texts(world, cell).contains(&format!("Item {handle}"));
    cells.iter().copied().find_map(|(entity, list)| {
        let carried = cells
            .iter()
            .any(|(other, at)| *at == list && reads(*other, SECOND_PARCEL));
        (reads(entity, handle) && carried != (handle == MAILBOX)).then_some(entity)
    })
}

/// Picks the item in the writing window.
fn pick(live: &mut Live, handle: u64) -> TestResult {
    live.client
        .option_press("the row of the item", |app| row(app, handle))
}

/// The cell that shows the item.
fn cell(app: &mut App, handle: u64) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Slot)>()
        .iter(world)
        .find(|(_, slot)| slot.item.is_some_and(|item| item.handle.get() == handle))
        .map(|(entity, _)| entity)
}

/// The field below this caption.
fn field(app: &mut App, caption: &str) -> Option<Entity> {
    let world = app.world_mut();
    let caption = world
        .query::<(Entity, &Text)>()
        .iter(world)
        .find_map(|(entity, text)| (text.0 == caption).then_some(entity))?;
    let parts = world.get::<Children>(world.get::<ChildOf>(caption)?.parent())?;
    let mut below = parts.iter().skip_while(|part| *part != caption).skip(1);
    below
        .next()
        .filter(|field| world.get::<EditableText>(*field).is_some())
}

fn written(app: &mut App, caption: &str) -> Option<String> {
    let field = field(app, caption)?;
    let field = app.world().get::<EditableText>(field)?;
    Some(field.value().to_string())
}

fn press(live: &mut Live, caption: &str) -> TestResult {
    live.client
        .option_press(caption, |app| button_captioned(app, caption))
}

/// Chooses the item in its menu; the window asks for its text and shows it as selected.
/// `reply` is the text the server has for it, if it is an item with a text.
fn choose(live: &mut Live, handle: u64, reply: Option<&LegacyReply>) -> TestResult {
    let find = |app: &mut App| cell(app, handle);
    live.client.scroll_sidebar_to("the item", find)?;
    live.client.player_right_click("the item", find)?;
    press(live, "Write ...")?;
    let (id, payload) = live.request(COMMAND_TYPE_ITEM_INSCRIPTION_READ)?;
    let expected = Request {
        item_handle: handle,
    };
    assert_eq!(payload, expected.encode().ok_or("request")?);
    // `item_inscription_wire` (`dispatch-items`): no reply for an item without a text.
    match reply {
        Some(reply) => live.reply(id, CommandStatus::Accepted, &reply.encode().ok_or("reply")?)?,
        None => live.reply(id, CommandStatus::Rejected, &[])?,
    }
    live.client.wait("the item in the window", |app| {
        Live::play(app).is_some_and(|play| {
            let panel = play.link.mail_panel();
            !panel.pending && panel.fields[0] == handle.to_string()
        })
    })
}

/// Presses the button, compares the mail command and answers it with this outcome.
fn exchange(live: &mut Live, button: &str, intent: &MailIntent, outcome: u8) -> TestResult {
    press(live, button)?;
    let (id, payload) = live.request(COMMAND_TYPE_MAIL.into())?;
    assert_eq!(
        payload,
        encode_intent(intent).map_err(fault)?,
        "{button}: {intent:?}"
    );
    live.reply(id, CommandStatus::Accepted, &[outcome])
}

/// The label takes the name and the town, and the mailbox gets the parcel the player chose.
/// The outcomes are those of `wire_post_outcome` and `mail_text.rs` in `dispatch-mail`.
#[test]
fn the_second_parcel_goes_to_the_name_and_town_on_its_label() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = join(size)?;
            let empty = LegacyReply {
                text: String::new(),
                max_length: 1999,
                writable: true,
            };
            choose(&mut live, LABEL, Some(&empty))?;
            live.client
                .option_type("the text", |app| field(app, TEXT), "Bryn")?;
            for state in [ButtonState::Pressed, ButtonState::Released] {
                live.client.key(KeyCode::Enter, Key::Enter, state)?;
            }
            for letter in ["T", "h", "a", "i", "s"] {
                live.client.type_text(&[(KeyCode::KeyX, letter)])?;
            }
            live.client.wait("the town below the name", |app| {
                written(app, TEXT).as_deref() == Some("Bryn\nThais")
            })?;
            let address = MailIntent::WriteText {
                item_handle: LABEL,
                text: "Bryn\nThais".into(),
            };
            exchange(&mut live, "Write", &address, 2)?;
            live.client.option_reads("Item text saved")?;
            press(&mut live, "Close")?;
            live.client.wait("the closed window", |app| {
                Live::play(app).is_some_and(|play| !play.link.mail_panel().open)
            })?;

            choose(&mut live, SECOND_PARCEL, None)?;
            pick(&mut live, MAILBOX)?;
            let post = MailIntent::Post {
                item_handle: SECOND_PARCEL,
                mailbox_handle: MAILBOX,
            };
            for (outcome, shown) in [
                (3, "Add a recipient address to the letter or parcel label"),
                (4, "Unknown recipient"),
                (1, "Mail posted"),
            ] {
                exchange(&mut live, "Post", &post, outcome)?;
                live.client.option_reads(shown)?;
            }
        }
        Ok(())
    })
}

/// The text of an item picked in the window is not read after the answer: the notice of that read would
/// replace "Mail posted".
#[test]
fn a_picked_item_keeps_the_answer_to_its_posting_on_the_window() -> TestResult {
    scenario(|| {
        let mut live = join(SIZES[0])?;
        live.client.wait("the mail of the session", |app| {
            Live::play(app).is_some_and(|play| play.link.mail_panel().selected)
        })?;
        live.client.press_chord("Ctrl+Alt+M")?;
        pick(&mut live, SECOND_PARCEL)?;
        // The window reads the text of the picked item; a parcel has none.
        let (id, _) = live.request(COMMAND_TYPE_ITEM_INSCRIPTION_READ)?;
        live.reply(id, CommandStatus::Rejected, &[])?;
        pick(&mut live, MAILBOX)?;
        let post = MailIntent::Post {
            item_handle: SECOND_PARCEL,
            mailbox_handle: MAILBOX,
        };
        exchange(&mut live, "Post", &post, 1)?;
        live.client.option_reads("Mail posted")?;
        assert!(
            live.request(COMMAND_TYPE_ITEM_INSCRIPTION_READ).is_err(),
            "the posted item is read, which replaces the answer"
        );
        Ok(())
    })
}
