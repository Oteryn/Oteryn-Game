//! The second of two letters read from its menu, with and without the line about its writer.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::Live,
};
use bevy::text::EditableText;
use oteryn_client_runtime::container_tree::{ContainerView, ContainerViews};
use oteryn_session::{
    item_inscription::{
        COMMAND_TYPE_ITEM_INSCRIPTION_ATTRIBUTION, COMMAND_TYPE_ITEM_INSCRIPTION_READ, LegacyReply,
        Reply,
    },
    test_support::wire::{
        DomainSnapshot,
        container_tree::{self, STATE_DOMAIN_CONTAINER_VIEWS},
        item_view,
    },
};

/// Item views, moves, worn items, container windows, mail, the reading of a text and its writer.
const CAPABILITIES: [u32; 7] = [4, 6, 12, 14, 115, 511, 596];
const LETTERS: [u64; 2] = [101, 102];
const TEXT: &str = "Meet me at the depot";
/// 1700000000 seconds since 1970.
const WRITER: &str = "Ally · 2023-11-14 22:13:20 UTC";

fn fault(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

/// The client with an open container that holds both letters.
fn join(size: [u32; 2], capabilities: &[u32]) -> TestResult<Live> {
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
            entries: vec![entry(LETTERS[0], 1)?, entry(LETTERS[1], 1)?],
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
    Live::new(size, capabilities, &domains)
}

fn second(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Slot)>()
        .iter(world)
        .find(|(_, slot)| {
            slot.item
                .is_some_and(|item| item.handle.get() == LETTERS[1])
        })
        .map(|(entity, _)| entity)
}

/// Opens the second letter from its menu; returns the number of the client's request.
fn read(live: &mut Live, kind: u32) -> TestResult<u64> {
    live.client.scroll_sidebar_to("the second letter", second)?;
    live.client
        .player_right_click("the second letter", second)?;
    live.client
        .click("Write ...", |app| button_captioned(app, "Write ..."))?;
    live.asks_for("the letter's text", kind, br#"{"item_handle":102}"#)
}

fn shows_text(live: &mut Live) -> TestResult {
    live.client.wait("the text of the letter", |app| {
        let world = app.world_mut();
        world
            .query::<&EditableText>()
            .iter(world)
            .any(|field| field.value() == TEXT)
    })
}

/// `game_textwindow/textwindow.lua` names the writer and the date above the text.
/// `reply` in dispatch's `gameplay_transport/item_inscription.rs` answers both commands.
#[test]
fn the_second_letter_is_read_with_the_name_of_its_writer() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = join(size, &CAPABILITIES)?;
            let id = read(&mut live, COMMAND_TYPE_ITEM_INSCRIPTION_ATTRIBUTION)?;
            let reply = Reply {
                text: TEXT.into(),
                max_length: 1999,
                writable: true,
                writer_name: Some("Ally".into()),
                written_at_unix_ms: Some(1_700_000_000_000),
            };
            live.server.accept(id, &reply.encode().ok_or("reply")?)?;
            shows_text(&mut live)?;
            live.client.option_reads(WRITER)?;

            // A server without the writers takes the older command.
            let mut live = join(size, &CAPABILITIES[..6])?;
            let id = read(&mut live, COMMAND_TYPE_ITEM_INSCRIPTION_READ)?;
            let reply = LegacyReply {
                text: TEXT.into(),
                max_length: 1999,
                writable: true,
            };
            live.server.accept(id, &reply.encode().ok_or("reply")?)?;
            shows_text(&mut live)?;
            assert!(!live.says("UTC"), "a date the server did not send");

            let mut live = join(size, &CAPABILITIES)?;
            let id = read(&mut live, COMMAND_TYPE_ITEM_INSCRIPTION_ATTRIBUTION)?;
            live.server.refuse(id, &[])?;
            live.client
                .option_reads("The server refused to read the item's text")?;
        }
        Ok(())
    })
}
