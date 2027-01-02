//! One of two carried bags emptied into the stash with the server's quote, on a real session.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::Live,
};
use oteryn_client_runtime::container_tree::{ContainerView, ContainerViews};
use oteryn_session::{
    ItemEntry,
    container_batch::{COMMAND_TYPE_STASH_CONTAINER, Reply},
    stash::{
        self as wire, COMMAND_TYPE_STASH_INTENT, StashAction, StashIntent, StashOutcome,
        StashReply, StashRow,
    },
    test_support::wire::{
        DomainSnapshot,
        container_tree::{self, STATE_DOMAIN_CONTAINER_VIEWS},
        item_view,
    },
};

/// Item views, moves, worn items, container windows, the stash and its whole containers.
const CAPABILITIES: [u32; 6] = [4, 6, 12, 14, 62, 601];
const BACKPACK: u64 = 100;
const FIRST_BAG: u64 = 101;
const SECOND_BAG: u64 = 102;

fn fault(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

fn item(handle: u64, definition: u32) -> TestResult<ItemEntry> {
    Ok(ItemEntry {
        appearance_id: 0,
        handle: handle.try_into()?,
        item_definition_ref: definition.try_into()?,
        count: 1_u32.try_into()?,
        sub_type: 0,
    })
}

/// The client in the game with two bags in the backpack, both open.
fn join(size: [u32; 2]) -> TestResult<Live> {
    let bags = vec![item(FIRST_BAG, 2001)?, item(SECOND_BAG, 2002)?];
    let inventory = item_view::encode_character_inventory_with_equip_drop(
        &item_view::CharacterInventory {
            main_backpack: Some(item(BACKPACK, 2000)?),
            entries: bags.clone(),
            equipment: Vec::new(),
        },
        true,
    )
    .map_err(fault)?;
    let corpse =
        item_view::encode_open_container(&item_view::OpenContainer::default()).map_err(fault)?;
    let view = |view_id, handle: u64, entries| -> TestResult<ContainerView> {
        Ok(ContainerView {
            view_id,
            container_handle: handle.try_into()?,
            parent_handle: None,
            capacity: 20,
            entries,
            browse: None,
        })
    };
    let views = container_tree::encode_container_views(&ContainerViews {
        views: vec![
            view(4, BACKPACK, bags)?,
            view(5, FIRST_BAG, vec![item(201, 2003)?])?,
            view(6, SECOND_BAG, vec![item(202, 2004)?])?,
        ],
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
    Live::new(size, &CAPABILITIES, &domains)
}

/// The client reads the stash; `browse` of `dispatch-items` (`stash.rs`) answers with its page.
fn page(live: &mut Live, quantity: u32) -> TestResult {
    let (id, payload) = live.request(COMMAND_TYPE_STASH_INTENT)?;
    let (intent, _) = wire::decode_stash_query(&payload).map_err(fault)?;
    let browse = StashIntent {
        page: 0,
        action: StashAction::Browse,
    };
    assert_eq!(intent, browse);
    let reply = wire::encode_stash_reply(&StashReply {
        outcome: StashOutcome::Opened,
        stowed_quantity: 0,
        transaction: None,
        page: 0,
        has_more: false,
        rows: vec![StashRow {
            handle: [21; 16],
            definition_key: "oteryn:item.tibia.i3286".into(),
            definition_revision: "r1".into(),
            quantity,
            migration_required: false,
            marketable: None,
            stack_maximum: None,
        }],
    })
    .map_err(fault)?;
    live.reply(id, CommandStatus::Accepted, &reply)?;
    let name = format!("Item 3286 × {quantity}");
    live.client.wait(&name, |app| listed(app, &name).is_some())
}

fn press(live: &mut Live, caption: &str) -> TestResult {
    live.client
        .option_press(caption, |app| button_captioned(app, caption))
}

/// The next command is this container request; returns its number.
fn asked(live: &mut Live, request: ContainerRequest) -> TestResult<u64> {
    let (id, payload) = live.request(COMMAND_TYPE_STASH_CONTAINER)?;
    assert_eq!(payload, request.encode(), "{request:?}");
    Ok(id)
}

/// Chooses the second bag and asks for its quote; returns the number of the request.
fn preview_the_second_bag(live: &mut Live) -> TestResult<u64> {
    let bag = item_facts::label(&item_facts::Names::default(), 2002);
    press(live, &format!("Stow {bag} × 1"))?;
    press(live, "Preview whole container")?;
    asked(
        live,
        ContainerRequest::Preview {
            source: SECOND_BAG.try_into()?,
            recursive: true,
        },
    )
}

/// The replies of `routing/stash_container.rs` in `gameplay/dispatch`: a refusal has no
/// payload, and a quote is confirmed by the number of the preview that got it.
fn answer(live: &mut Live, id: u64, reply: Reply) -> TestResult {
    let bytes = reply.encode().ok_or("a reply without objects")?;
    live.reply(id, CommandStatus::Accepted, &bytes)
}

#[test]
fn the_second_bag_is_stowed_with_the_quote_on_the_window() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = join(size)?;
            live.client.wait("the stash of the session", |app| {
                Live::play(app).is_some_and(|play| {
                    let panel = play.link.stash_panel();
                    panel.container_selected && panel.carried.len() >= 3
                })
            })?;
            live.client.press_chord("Ctrl+S")?;
            page(&mut live, 30)?;

            let id = preview_the_second_bag(&mut live)?;
            live.reply(id, CommandStatus::Rejected, &[])?;
            live.client.option_reads("Sorry, not possible.")?;

            let id = preview_the_second_bag(&mut live)?;
            answer(&mut live, id, Reply::Preview(23))?;
            live.client
                .option_reads("Stow 23 objects from this container?")?;
            // The way back sends nothing: the next command is another preview.
            press(&mut live, "Cancel (Esc)")?;

            let id = preview_the_second_bag(&mut live)?;
            answer(&mut live, id, Reply::Preview(24))?;
            live.client
                .option_reads("Stow 24 objects from this container?")?;
            press(&mut live, "Confirm stow")?;
            let preview = id.try_into()?;
            let id = asked(&mut live, ContainerRequest::Confirm { preview })?;
            answer(&mut live, id, Reply::Committed(24))?;
            page(&mut live, 54)?;
            live.client.option_reads("Stowed 24 objects.")?;
        }
        Ok(())
    })
}
