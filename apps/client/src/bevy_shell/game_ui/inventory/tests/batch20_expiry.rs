//! The options of the time on items in a bag, and the frame rate and the command time over the
//! map, with the whole client on a real session.
use super::*;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, options_page::named, scenario},
    game_ui::live_client_tests::{Live, Server},
};
use bevy::time::TimeUpdateStrategy;
use oteryn_client_runtime::{
    container_tree::{ContainerView, ContainerViews},
    timed_item::{
        COMMAND_TYPE_TIMED_ITEM_INTENT, TimedAction, TimedDisposition, TimedItemIntent,
        TimedItemResult, encode_timed_item_intent, encode_timed_item_result,
    },
};
use oteryn_session::test_support::wire::{
    DomainSnapshot,
    container_tree::{STATE_DOMAIN_CONTAINER_VIEWS, encode_container_views},
    item_view,
};
use std::time::Duration;

const BACKPACK: u64 = 100;
/// An item whose time already runs.
const RUNNING: u64 = 101;
/// An item nobody has used yet: the server has no change of its time on record.
const UNUSED: u64 = 102;
const INTERFACE: [&str; 2] = ["options.advanced", "options.page.Interface"];

/// The client in the game with the worn backpack open and both items in it.
fn join(size: [u32; 2], expiry_containers: bool) -> TestResult<Live> {
    let entries = vec![entry(RUNNING, 1)?, entry(UNUSED, 1)?];
    let inventory = item_view::encode_character_inventory_with_equip_drop(
        &item_view::CharacterInventory {
            main_backpack: Some(entry(BACKPACK, 1)?),
            entries: entries.clone(),
            equipment: Vec::new(),
        },
        true,
    )
    .map_err(|error| format!("{error:?}"))?;
    let corpse = item_view::encode_open_container(&item_view::OpenContainer::default())
        .map_err(|error| format!("{error:?}"))?;
    let views = encode_container_views(&ContainerViews {
        views: vec![ContainerView {
            view_id: 4,
            container_handle: BACKPACK.try_into()?,
            parent_handle: None,
            capacity: 20,
            entries,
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
    // Item views, moves, worn items, container windows and timed items.
    let (play, server) = Server::admit(&[4, 6, 12, 14, 39], &domains)?;
    let client = Client::new(size, |owner, _| {
        owner.play = Some(play);
        let preferences = &mut owner.settings.preferences;
        preferences.expiry_containers = expiry_containers;
        // The option for worn items would ask about the worn backpack first.
        preferences.expiry_inventory = false;
        Ok(())
    })?;
    let mut live = Live { client, server };
    live.client.wait("the items", |app| {
        held(app, RUNNING).is_some() && held(app, UNUSED).is_some()
    })?;
    Ok(live)
}

/// The cell of the open backpack that holds this item.
fn held(app: &mut App, handle: u64) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Slot)>()
        .iter(world)
        .find_map(|(entity, slot)| {
            (matches!(slot.location, Location::Container { view: 4, .. })
                && slot.item.is_some_and(|item| item.handle.get() == handle))
            .then_some(entity)
        })
}

/// The time on the running and on the unused item.
fn times(app: &mut App) -> [Option<String>; 2] {
    [RUNNING, UNUSED].map(|handle| {
        let cell = held(app, handle)?;
        let world = app.world_mut();
        world
            .query_filtered::<(&Text, &ChildOf), With<super::super::expiry::Expiry>>()
            .iter(world)
            .find_map(|(text, parent)| (parent.parent() == cell).then(|| text.0.clone()))
    })
}

fn reads(live: &mut Live, wanted: [Option<&str>; 2]) -> TestResult {
    let shown = live.client.wait("the times", |app| {
        times(app).each_ref().map(Option::as_deref) == wanted
    });
    shown.map_err(|error| {
        let seen = times(&mut live.client.app);
        format!("{error}: {seen:?}, not {wanted:?}").into()
    })
}

/// Clicks the options on the page behind these controls and closes the window with OK.
fn turn(live: &mut Live, path: &[&str], options: &[&str]) -> TestResult {
    live.client.open_options(path)?;
    for option in options {
        live.client.option_click(option)?;
    }
    live.client.close_options()
}

/// The server hears the client ask about this item.
fn asked(live: &mut Live, id: u64, handle: u64) -> TestResult {
    let inspect = encode_timed_item_intent(TimedItemIntent {
        action: TimedAction::Inspect,
        target: handle.try_into()?,
        expected_revision: 0,
        npc: None,
    })
    .map_err(|error| format!("{error:?}"))?;
    live.server
        .command(id, COMMAND_TYPE_TIMED_ITEM_INTENT, &inspect)
}

fn answered(live: &mut Live, id: u64, revision: u64, remaining_ms: u64) -> TestResult {
    let timed = encode_timed_item_result(TimedItemResult {
        disposition: TimedDisposition::Ok,
        revision,
        charges: None,
        remaining_ms: Some(remaining_ms),
        retired: false,
        fee_gold: 0,
    })
    .map_err(|error| format!("{error:?}"))?;
    live.server.accept(id, &timed)
}

/// `client_options/data_options.lua` has one option for containers and one for unused items.
#[test]
fn the_time_on_items_in_a_bag_follows_the_container_and_the_unused_option() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let default = crate::play::ReferencePreferences::default().expiry_containers;
            assert!(default, "OTClient has the option on from the start");
            let mut live = join(size, default)?;
            asked(&mut live, 1, RUNNING)?;
            answered(&mut live, 1, 1, 90_000)?;
            reads(&mut live, [Some("1m30"), None])?;
            // The client asks about one item each second.
            for step in [Duration::from_secs(1), Duration::ZERO] {
                live.client
                    .app
                    .insert_resource(TimeUpdateStrategy::ManualDuration(step));
                live.client.app.update();
            }
            asked(&mut live, 2, UNUSED)?;
            answered(&mut live, 2, 0, 45_000)?;
            live.client
                .app
                .insert_resource(TimeUpdateStrategy::Automatic);
            turn(&mut live, &INTERFACE, &["interface.expiry_unused"])?;
            reads(&mut live, [Some("1m30"), Some("45s")])?;
            // The window opens again on the page it was closed on.
            turn(&mut live, &[], &["interface.expiry_unused"])?;
            reads(&mut live, [Some("1m30"), None])?;
            turn(&mut live, &[], &["interface.expiry_containers"])?;
            reads(&mut live, [None, None])?;
            assert!(held(&mut live.client.app, RUNNING).is_some());
        }
        Ok(())
    })
}

/// The text over the map; `None` while it is hidden.
fn indicator(app: &mut App) -> Option<String> {
    let entity = named(app, "performance.indicator")?;
    let world = app.world();
    (world.get::<Node>(entity)?.display != Display::None)
        .then(|| world.get::<Text>(entity).map(|text| text.0.clone()))?
}

/// The number between these two texts of the indicator.
fn number(app: &mut App, before: &str, after: &str) -> Option<u64> {
    let text = indicator(app)?;
    let (_, rest) = text.split_once(before)?;
    rest.split(after).next()?.parse().ok()
}

#[test]
fn the_frame_rate_and_the_measured_command_time_stand_over_the_map() -> TestResult {
    scenario(|| {
        for size in SIZES {
            // Without this option the client sends nothing by itself.
            let mut live = join(size, false)?;
            assert_eq!(indicator(&mut live.client.app), None, "both are off");
            turn(
                &mut live,
                &["options.advanced", "options.page.Graphics"],
                &["graphics.show_fps", "graphics.show_latency"],
            )?;
            live.client.wait("a frame rate", |app| {
                number(app, "FPS: ", " | ").is_some_and(|rate| rate > 0)
            })?;
            let text = indicator(&mut live.client.app).ok_or("no indicator")?;
            assert!(text.ends_with("Command RTT: —"), "no command yet: {text}");

            // The client asks about an item by itself once this option is on.
            turn(
                &mut live,
                &["options.page.Interface"],
                &["interface.expiry_containers"],
            )?;
            asked(&mut live, 1, RUNNING)?;
            // The server takes this long, so the measured time is at least as long.
            std::thread::sleep(Duration::from_millis(30));
            answered(&mut live, 1, 1, 90_000)?;
            live.client.wait("the command time", |app| {
                number(app, "Command RTT: ", " ms (").is_some_and(|time| time >= 30)
            })?;
        }
        Ok(())
    })
}
