//! The content of a container moved to another one or stowed, over a real session.
use super::*;
use crate::bevy_shell::ui::toolbar::grid::ControlButton;
use crate::bevy_shell::{
    click_harness::{
        Client, SIZES, TestResult, options_page::named, player_keys::button_captioned, scenario,
    },
    game_ui::live_client_tests::{Live, Server},
};
use oteryn_client_runtime::container_tree::{ContainerView, ContainerViews};
use oteryn_protocol_oteryn::logout;
use oteryn_session::{
    container_batch::{
        CAPABILITY_STASH_CONTAINER_V1, COMMAND_TYPE_STASH_CONTAINER, Reply, Request,
    },
    container_tree::ContainerViewIntent,
    stash::{
        self, CAPABILITY_STASH_V1, COMMAND_TYPE_STASH_INTENT, StashAction, StashFilter,
        StashIntent, StashOutcome, StashReply,
    },
    test_support::wire::{
        DomainSnapshot,
        container_tree::{
            self, COMMAND_TYPE_CONTAINER_VIEW_INTENT, DELTA_TYPE_CONTAINER_VIEWS_V1,
            STATE_DOMAIN_CONTAINER_VIEWS,
        },
        item_view,
    },
};

#[path = "batch26_managed.rs"]
mod batch26_managed;
pub(super) use batch26_managed::choice;

pub(super) const BACKPACK: u64 = 100;
const BAG: u64 = 200;

pub(super) fn window(
    view_id: u8,
    handle: u64,
    entries: Vec<ItemEntry>,
) -> TestResult<ContainerView> {
    Ok(ContainerView {
        view_id,
        container_handle: handle.try_into()?,
        parent_handle: None,
        capacity: 20,
        entries,
        browse: None,
    })
}

pub(super) fn single(handles: &[u64]) -> TestResult<Vec<ItemEntry>> {
    handles.iter().map(|handle| entry(*handle, 1)).collect()
}

fn encoded(views: Vec<ContainerView>) -> TestResult<Vec<u8>> {
    Ok(
        container_tree::encode_container_views(&ContainerViews { views })
            .map_err(|error| format!("{error:?}"))?,
    )
}

/// The client in the game with these windows open, the first one being the worn backpack.
pub(super) fn join(size: [u32; 2], further: &[u32], views: Vec<ContainerView>) -> TestResult<Live> {
    let inventory = item_view::encode_character_inventory_with_equip_drop(
        &item_view::CharacterInventory {
            main_backpack: Some(entry(BACKPACK, 1)?),
            entries: views
                .first()
                .map(|view| view.entries.clone())
                .unwrap_or_default(),
            equipment: Vec::new(),
        },
        true,
    )
    .map_err(|error| format!("{error:?}"))?;
    let corpse = item_view::encode_open_container(&item_view::OpenContainer::default())
        .map_err(|error| format!("{error:?}"))?;
    let views = encoded(views)?;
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
    // Item views, moves, worn items and container windows.
    let mut capabilities = vec![4, 6, 12, 14];
    capabilities.extend(further);
    let (play, server) = Server::admit(&capabilities, &domains)?;
    let client = Client::new(size, |owner, _| {
        owner.play = Some(play);
        // The battle list would share the height of the sidebar with the containers.
        owner
            .settings
            .preferences
            .visible_panels
            .retain(|panel| panel != "battle");
        Ok(())
    })?;
    Ok(Live { client, server })
}

/// Clicks the menu button in the title of this window.
pub(super) fn open_menu(live: &mut Live, view: u8) -> TestResult {
    let name = format!("inventory.container.{view}.menu");
    let find = |app: &mut App| named(app, &name);
    live.client.scroll_sidebar_to("the menu button", find)?;
    live.client.click("the menu button", find)
}

/// The handles of the items in this window.
pub(super) fn shown(app: &mut App, wanted: u8) -> Vec<u64> {
    let world = app.world_mut();
    let mut items: Vec<u64> = world
        .query::<&Slot>()
        .iter(world)
        .filter(|slot| matches!(slot.location, Location::Container { view, .. } if view == wanted))
        .filter_map(|slot| slot.item)
        .map(|item| item.handle.get())
        .collect();
    items.sort_unstable();
    items
}

/// The cell with this item, in a window or among the worn items.
pub(super) fn cell(app: &mut App, handle: u64) -> Option<Entity> {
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

pub(super) fn reads(app: &mut App, part: &str) -> bool {
    let world = app.world_mut();
    world
        .query::<&Text>()
        .iter(world)
        .any(|text| text.0.contains(part))
}

/// The server hears the move of this item into the bag as the next command.
fn moves(live: &mut Live, id: u64, item: u64) -> TestResult {
    let intent = item_view::encode_item_move_intent_for(
        &item_view::ItemMoveIntent {
            source: item.try_into()?,
            destination: item_view::ItemMoveDestination::Container(BAG.try_into()?, None),
        },
        item_view::ItemMoveSelection {
            equip_drop: true,
            container_tree: true,
            ..Default::default()
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    live.server
        .command(id, item_view::COMMAND_TYPE_ITEM_MOVE_INTENT, &intent)
}

fn answers(live: &mut Live, id: u64, outcome: item_view::ItemMoveOutcome) -> TestResult {
    let result =
        item_view::encode_item_move_result(outcome).map_err(|error| format!("{error:?}"))?;
    live.server.accept(id, &result)
}

/// The first cell of the bag in reading order; the order of the query changes under the pointer.
fn first_cell(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Slot, &bevy::ui::UiGlobalTransform)>()
        .iter(world)
        .filter(|(_, slot, _)| matches!(slot.location, Location::Container { view: 5, .. }))
        .min_by(|(_, _, a), (_, _, b)| {
            a.translation
                .y
                .total_cmp(&b.translation.y)
                .then(a.translation.x.total_cmp(&b.translation.x))
        })
        .map(|(entity, ..)| entity)
}

/// The second move and the closing wait for the first move when the player logs out. The server
/// refuses the logout: neither goes out late, and the bag closes with the next click.
#[test]
fn a_refused_logout_frees_the_bag_whose_closing_was_still_waiting() -> TestResult {
    scenario(|| {
        let mut live = join(
            [1920, 1080],
            &[logout::CAPABILITY_LOGOUT_V1],
            vec![
                window(4, BACKPACK, single(&[11, 12])?)?,
                window(5, BAG, Vec::new())?,
            ],
        )?;
        live.client
            .app
            .world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .miscellaneous
            .confirm_logout = false;
        live.client
            .wait("the items", |app| shown(app, 4) == [11, 12])?;
        for item in [11, 12] {
            live.client
                .drag(("the item", |app| cell(app, item)), ("the bag", first_cell))?;
        }
        let close = |app: &mut App| named(app, "inventory.container.5.close");
        live.client.click("close the bag", close)?;
        moves(&mut live, 1, 11)?;
        live.client.click("Logout", |app| {
            let world = app.world_mut();
            world
                .query::<(Entity, &ControlButton)>()
                .iter(world)
                .find_map(|(entity, button)| {
                    matches!(button, ControlButton::Logout).then_some(entity)
                })
        })?;
        answers(&mut live, 1, item_view::ItemMoveOutcome::Moved)?;
        let (id, _) = live.asks("the logout", logout::COMMAND_TYPE_LOGOUT_INTENT)?;
        let refusal = logout::encode_logout_result(logout::LogoutResult::InFight {
            retry_after_ms: 60_000,
        })
        .map_err(|error| format!("{error:?}"))?;
        live.server.refuse(id, &refusal)?;
        live.shows("You may not logout during a fight (60 s)")?;
        live.client.click("close the bag", close)?;
        let close = container_tree::encode_container_view_intent(&ContainerViewIntent::Close {
            view_id: 5,
        })
        .map_err(|error| format!("{error:?}"))?;
        live.asks_for("the bag", COMMAND_TYPE_CONTAINER_VIEW_INTENT, &close)?;
        Ok(())
    })
}

/// Two quick moves and the closing of the bag reach the server in the order the player made them.
#[test]
fn actions_made_before_an_answer_are_kept_and_sent_in_order() -> TestResult {
    scenario(|| {
        let mut live = join(
            [1920, 1080],
            &[],
            vec![
                window(4, BACKPACK, single(&[11, 12])?)?,
                window(5, BAG, Vec::new())?,
            ],
        )?;
        live.client
            .wait("the items", |app| shown(app, 4) == [11, 12])?;
        for item in [11, 12] {
            live.client
                .drag(("the item", |app| cell(app, item)), ("the bag", first_cell))?;
        }
        live.client.click("close the bag", |app| {
            named(app, "inventory.container.5.close")
        })?;
        moves(&mut live, 1, 11)?;
        answers(&mut live, 1, item_view::ItemMoveOutcome::Moved)?;
        live.client.wait("the waiting actions sent", |app| {
            Live::play(app).is_some_and(|play| play.link.queued_actions() == 0)
        })?;
        moves(&mut live, 2, 12)?;
        answers(&mut live, 2, item_view::ItemMoveOutcome::Moved)?;
        let close = container_tree::encode_container_view_intent(&ContainerViewIntent::Close {
            view_id: 5,
        })
        .map_err(|error| format!("{error:?}"))?;
        live.server
            .command(3, COMMAND_TYPE_CONTAINER_VIEW_INTENT, &close)
    })
}

/// The next command after the refusal is the player's own, so the third item is not sent.
#[test]
fn move_contents_sends_the_items_in_order_and_a_refusal_keeps_the_rest_shown() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = join(
                size,
                &[],
                vec![
                    window(4, BACKPACK, single(&[11, 12, 13])?)?,
                    window(5, BAG, Vec::new())?,
                ],
            )?;
            live.client
                .wait("the items", |app| shown(app, 4) == [11, 12, 13])?;
            open_menu(&mut live, 4)?;
            live.client
                .click("Move contents", |app| named(app, "inventory.bulk.open"))?;
            live.client
                .click("the bag", |app| named(app, "inventory.bulk.destination"))?;
            moves(&mut live, 1, 11)?;
            live.server.push(
                STATE_DOMAIN_CONTAINER_VIEWS,
                1,
                DELTA_TYPE_CONTAINER_VIEWS_V1,
                &encoded(vec![
                    window(4, BACKPACK, single(&[12, 13])?)?,
                    window(5, BAG, single(&[11])?)?,
                ])?,
            )?;
            answers(&mut live, 1, item_view::ItemMoveOutcome::Moved)?;
            moves(&mut live, 2, 12)?;
            answers(&mut live, 2, item_view::ItemMoveOutcome::NoRoom)?;
            live.client.wait("the refusal", |app| {
                Live::play(app).is_some_and(|play| !play.link.item_movement().pending)
            })?;
            live.client.wait("the items that stay", |app| {
                shown(app, 4) == [12, 13] && shown(app, 5) == [11]
            })?;

            let find = |app: &mut App| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &Control)>()
                    .iter(world)
                    .find_map(|(entity, control)| {
                        matches!(control, Control::Close { view: 5, .. }).then_some(entity)
                    })
            };
            live.client.scroll_sidebar_to("Close", find)?;
            live.client.click("Close", find)?;
            let close = container_tree::encode_container_view_intent(&ContainerViewIntent::Close {
                view_id: 5,
            })
            .map_err(|error| format!("{error:?}"))?;
            live.server
                .command(3, COMMAND_TYPE_CONTAINER_VIEW_INTENT, &close)?;
        }
        Ok(())
    })
}

/// The stash request for this action on the first page, without a filter.
fn stash_request(live: &mut Live, id: u64, action: StashAction) -> TestResult {
    let query = stash::encode_stash_query(
        StashIntent { page: 0, action },
        Some(&StashFilter::default()),
    )
    .map_err(|error| format!("{error:?}"))?;
    live.server.command(id, COMMAND_TYPE_STASH_INTENT, &query)
}

fn stash_reply(live: &mut Live, id: u64, outcome: StashOutcome, stowed: u32) -> TestResult {
    let reply = stash::encode_stash_reply(&StashReply {
        outcome,
        stowed_quantity: stowed,
        transaction: (stowed > 0).then_some([7; 16]),
        page: 0,
        has_more: false,
        rows: Vec::new(),
    })
    .map_err(|error| format!("{error:?}"))?;
    live.server.accept(id, &reply)
}

/// The backpack with five and three of the same item and a session with the stash.
fn with_stash(size: [u32; 2]) -> TestResult<Live> {
    let mut live = join(
        size,
        // The depot, the stash and the stow of a whole container.
        &[37, CAPABILITY_STASH_V1, CAPABILITY_STASH_CONTAINER_V1],
        vec![window(4, BACKPACK, vec![entry(11, 5)?, entry(12, 3)?])?],
    )?;
    live.client.wait("the items the stash takes", |app| {
        shown(app, 4) == [11, 12]
            && Live::play(app).is_some_and(|play| {
                let panel = play.link.stash_panel();
                panel.selected && panel.container_selected && panel.carried.len() == 3
            })
    })?;
    Ok(live)
}

fn asked(live: &mut Live) -> TestResult {
    live.client.wait("the request", |app| {
        Live::play(app).is_some_and(|play| play.link.stash_panel().pending)
    })
}

/// Opens the menu of the item and clicks the entry, which asks the server.
fn stow(live: &mut Live, item: u64, caption: &str) -> TestResult {
    live.client
        .player_right_click("the item", |app| cell(app, item))?;
    live.client
        .click(caption, |app| button_captioned(app, caption))?;
    asked(live)
}

#[test]
fn stow_sends_the_clicked_item_and_says_how_many_left() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = with_stash(size)?;
            stow(&mut live, 11, "Stow")?;
            // The client looks at the stash before it changes it.
            stash_request(&mut live, 1, StashAction::Browse)?;
            stash_reply(&mut live, 1, StashOutcome::Opened, 0)?;
            stash_request(&mut live, 2, StashAction::Stow(11.try_into()?))?;
            stash_reply(&mut live, 2, StashOutcome::Committed, 5)?;
            live.client
                .wait("the stowed amount", |app| reads(app, "Stowed 5 objects."))?;
        }
        Ok(())
    })
}

/// The server counts the content first, and the player agrees to that count.
#[test]
fn stow_content_asks_with_the_server_s_amount_and_confirms_that_container() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = with_stash(size)?;
            stow(&mut live, BACKPACK, "Stow container's content")?;
            let preview = Request::Preview {
                source: BACKPACK.try_into()?,
                recursive: true,
            };
            live.server
                .command(1, COMMAND_TYPE_STASH_CONTAINER, &preview.encode())?;
            let quote = Reply::Preview(8).encode().ok_or("no quote")?;
            live.server.accept(1, &quote)?;
            live.client.wait("the question", |app| {
                reads(app, "Stow 8 objects from this container?")
            })?;
            live.client
                .click("Confirm stow", |app| button_captioned(app, "Confirm stow"))?;
            asked(&mut live)?;
            let confirm = Request::Confirm {
                preview: 1.try_into()?,
            };
            live.server
                .command(2, COMMAND_TYPE_STASH_CONTAINER, &confirm.encode())?;
            let stowed = Reply::Committed(8).encode().ok_or("no answer")?;
            live.server.accept(2, &stowed)?;
            live.client.wait("the answer and the new look", |app| {
                Live::play(app).is_some_and(|play| {
                    let panel = play.link.stash_panel();
                    panel.container_stowed.is_some() && panel.pending
                })
            })?;
            stash_request(&mut live, 3, StashAction::Browse)?;
            stash_reply(&mut live, 3, StashOutcome::Opened, 0)?;
            live.client
                .wait("the stowed amount", |app| reads(app, "Stowed 8 objects."))?;
        }
        Ok(())
    })
}
