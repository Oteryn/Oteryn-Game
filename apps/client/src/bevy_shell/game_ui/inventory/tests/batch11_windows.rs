//! Container windows of the whole client on a real session: close, and the pages of a big one.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, options_page::named, scenario},
    game_ui::live_client_tests::Live,
};
use oteryn_client_runtime::container_tree::{ContainerView, ContainerViews};
use oteryn_session::{
    container_tree::{ContainerPage, ContainerViewIntent},
    test_support::wire::{
        DomainSnapshot,
        container_tree::{
            self, COMMAND_TYPE_CONTAINER_VIEW_INTENT, COMMAND_TYPE_CONTAINER_VIEW_SEEK,
            ContainerViewOutcome, DELTA_TYPE_CONTAINER_VIEWS_V1, STATE_DOMAIN_CONTAINER_VIEWS,
        },
        item_view,
    },
};

/// Item views, moves, worn items, container windows and container pages.
const CAPABILITIES: [u32; 5] = [4, 6, 12, 14, container_tree::CAPABILITY_CONTAINER_PAGES_V1];

/// A window of the container with this handle and the items with these handles.
fn window(view_id: u8, handle: u64, items: impl Iterator<Item = u64>) -> TestResult<ContainerView> {
    Ok(ContainerView {
        view_id,
        container_handle: handle.try_into()?,
        parent_handle: None,
        capacity: 20,
        entries: items.map(|item| entry(item, 1)).collect::<Result<_, _>>()?,
        browse: None,
    })
}

fn encoded(views: Vec<ContainerView>) -> TestResult<Vec<u8>> {
    Ok(
        container_tree::encode_container_views(&ContainerViews { views })
            .map_err(|error| format!("{error:?}"))?,
    )
}

fn join(size: [u32; 2], views: Vec<ContainerView>) -> TestResult<Live> {
    let inventory =
        item_view::encode_character_inventory(&item_view::CharacterInventory::default())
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
    Live::new(size, &CAPABILITIES, &domains)
}

/// The handles of the items in this window, or nothing when there is no window.
fn shown(app: &mut App, wanted: u8) -> Vec<u64> {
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

fn close(app: &mut App, wanted: u8) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| {
            matches!(control, Control::Close { view, .. } if *view == wanted).then_some(entity)
        })
}

#[test]
fn close_asks_the_server_and_the_answer_removes_that_window_only() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let kept = window(5, 200, 201..203)?;
            let mut live = join(size, vec![window(4, 100, 101..104)?, kept.clone()])?;
            live.client
                .wait("both windows", |app| shown(app, 4) == [101, 102, 103])?;
            let find = |app: &mut App| close(app, 4);
            live.client.scroll_sidebar_to("Close", find)?;
            live.client.click("Close", find)?;
            let intent =
                container_tree::encode_container_view_intent(&ContainerViewIntent::Close {
                    view_id: 4,
                })
                .map_err(|error| format!("{error:?}"))?;
            live.server
                .command(1, COMMAND_TYPE_CONTAINER_VIEW_INTENT, &intent)?;
            live.server.accept(
                1,
                &container_tree::encode_container_view_result(ContainerViewOutcome::Closed),
            )?;
            live.server.push(
                STATE_DOMAIN_CONTAINER_VIEWS,
                1,
                DELTA_TYPE_CONTAINER_VIEWS_V1,
                &encoded(vec![kept])?,
            )?;
            live.client
                .wait("the window gone and the other one kept", |app| {
                    close(app, 4).is_none()
                        && shown(app, 4).is_empty()
                        && close(app, 5).is_some()
                        && shown(app, 5) == [201, 202]
                })?;
        }
        Ok(())
    })
}

/// A window shows twelve of the items at once; the server names the first twenty of them until
/// the player turns the page.
#[test]
fn the_next_page_of_a_full_48_slot_container_shows_item_21() -> TestResult {
    const ITEM_21: u64 = 121;
    scenario(|| {
        for size in SIZES {
            let mut live = join(size, vec![window(4, 100, 101..121)?])?;
            live.client.wait("the first page", |app| {
                shown(app, 4) == (101..113).collect::<Vec<_>>()
            })?;
            let next = |app: &mut App| named(app, "inventory.container.page.next");
            live.client.scroll_sidebar_to("Next", next)?;
            live.client.click("Next", next)?;
            // The window, the offset in two bytes and the size of a page.
            live.server
                .command(1, COMMAND_TYPE_CONTAINER_VIEW_SEEK, &[4, 12, 0, 12])?;
            let page = ContainerPage {
                offset: 12,
                total: 48,
                page_size: 12,
            };
            live.server.accept(1, &page.encode())?;
            live.server.push(
                STATE_DOMAIN_CONTAINER_VIEWS,
                1,
                DELTA_TYPE_CONTAINER_VIEWS_V1,
                &encoded(vec![window(4, 100, 113..125)?])?,
            )?;
            live.client
                .wait("item 21", |app| shown(app, 4).contains(&ITEM_21))?;
            assert_eq!(
                shown(&mut live.client.app, 4),
                (113..125).collect::<Vec<_>>()
            );
            live.client.wait("the page number", |app| {
                let world = app.world_mut();
                world
                    .query::<&Text>()
                    .iter(world)
                    .any(|text| text.0 == "Page 2 of 4")
            })?;
        }
        Ok(())
    })
}
