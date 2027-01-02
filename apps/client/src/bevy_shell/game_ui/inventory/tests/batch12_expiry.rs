//! The remaining time on a worn item, over the whole client on a real session.
use super::super::expiry::Expiry;
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use bevy::time::TimeUpdateStrategy;
use oteryn_client_runtime::timed_item::{
    COMMAND_TYPE_TIMED_ITEM_INTENT, TimedAction, TimedDisposition, TimedItemIntent,
    TimedItemResult, encode_timed_item_intent, encode_timed_item_result,
};
use oteryn_session::{
    item_movement::EquippedItem,
    test_support::wire::{DomainSnapshot, item_view},
};
use std::time::Duration;

const RING: u64 = 91;

fn join(size: [u32; 2]) -> TestResult<Live> {
    let inventory = item_view::encode_character_inventory_with_equip_drop(
        &item_view::CharacterInventory {
            equipment: vec![EquippedItem {
                slot: EquipmentSlot::Ring,
                item: entry(RING, 1)?,
            }],
            ..Default::default()
        },
        true,
    )
    .map_err(|error| format!("{error:?}"))?;
    let corpse = item_view::encode_open_container(&item_view::OpenContainer::default())
        .map_err(|error| format!("{error:?}"))?;
    let domains = [
        (item_view::STATE_DOMAIN_CHARACTER_INVENTORY, &inventory),
        (item_view::STATE_DOMAIN_OPEN_CONTAINER, &corpse),
    ]
    .map(|(domain_id, payload)| DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type: 1,
        payload,
    });
    // Item views, moves, worn items and timed items.
    Live::new(size, &[4, 6, 12, 39], &domains)
}

/// Whether the slot of the ring shows the item.
fn worn(app: &mut App) -> bool {
    let world = app.world_mut();
    world.query::<&Slot>().iter(world).any(|slot| {
        slot.location == Location::Equipment(EquipmentSlot::Ring)
            && slot.item.is_some_and(|item| item.handle.get() == RING)
    })
}

/// This label on the slot of the ring.
fn label(app: &mut App, wanted: Expiry) -> Option<(String, Node)> {
    let world = app.world_mut();
    world
        .query::<(&Text, &Node, &ChildOf, &Expiry)>()
        .iter(world)
        .find_map(|(text, node, parent, part)| {
            let slot = world.get::<Slot>(parent.parent())?;
            (*part == wanted && slot.location == Location::Equipment(EquipmentSlot::Ring))
                .then(|| (text.0.clone(), node.clone()))
        })
}

/// The remaining time on the slot of the ring.
fn remaining(app: &mut App) -> Option<String> {
    label(app, Expiry::Time).map(|(text, _)| text)
}

fn reads(app: &mut App, text: &str) -> bool {
    remaining(app).as_deref() == Some(text)
}

/// The clock of the client goes on by this much and stops again.
fn pass(live: &mut Live, time: Duration) {
    for step in [time, Duration::ZERO] {
        live.client
            .app
            .insert_resource(TimeUpdateStrategy::ManualDuration(step));
        live.client.app.update();
    }
}

/// Clicks the option on the page behind these controls and closes the window with OK.
fn click_the_option(live: &mut Live, path: &[&str]) -> TestResult {
    live.client.open_options(path)?;
    live.client.option_click("interface.expiry_inventory")?;
    live.client.close_options()
}

/// The server hears the client ask about the ring and answers; the clock of the client stands.
fn inspected(live: &mut Live, charges: Option<u32>, remaining_ms: u64) -> TestResult {
    let inspect = encode_timed_item_intent(TimedItemIntent {
        action: TimedAction::Inspect,
        target: RING.try_into()?,
        expected_revision: 0,
        npc: None,
    })
    .map_err(|error| format!("{error:?}"))?;
    live.server
        .command(1, COMMAND_TYPE_TIMED_ITEM_INTENT, &inspect)?;
    pass(live, Duration::ZERO);
    let timed = encode_timed_item_result(TimedItemResult {
        disposition: TimedDisposition::Ok,
        revision: 1,
        charges,
        remaining_ms: Some(remaining_ms),
        retired: false,
        fee_gold: 0,
    })
    .map_err(|error| format!("{error:?}"))?;
    live.server.accept(1, &timed)
}

/// OTClient writes 90 seconds as "1m30" and less than a minute as "59s" (`uiitem.cpp`).
#[test]
fn a_worn_ring_counts_down_only_while_the_option_is_on() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = join(size)?;
            live.client.wait("the ring", worn)?;
            // OTClient has the option on from the start.
            inspected(&mut live, None, 90_000)?;
            live.client.wait("90 seconds", |app| reads(app, "1m30"))?;
            for (time, text) in [(30, "1m00"), (1, "59s")] {
                pass(&mut live, Duration::from_secs(time));
                assert_eq!(remaining(&mut live.client.app).as_deref(), Some(text));
            }

            live.client
                .app
                .insert_resource(TimeUpdateStrategy::Automatic);
            live.client.app.update();
            assert!(remaining(&mut live.client.app).is_some());
            click_the_option(&mut live, &["options.advanced", "options.page.Interface"])?;
            live.client
                .wait("no time on the ring", |app| remaining(app).is_none())?;
            assert!(worn(&mut live.client.app));
        }
        Ok(())
    })
}

/// OTClient draws a duration only above 0 seconds at the bottom left and the charges as a bare
/// number at the top left (`uiitem.cpp`). The bottom right corner is for the stack count.
#[test]
fn a_ring_shows_its_charges_beside_the_time() -> TestResult {
    scenario(|| {
        for (size, charges) in [(SIZES[0], Some(5)), (SIZES[1], None)] {
            let mut live = join(size)?;
            live.client.wait("the ring", worn)?;
            inspected(&mut live, charges, 2_000)?;
            live.client.wait("2 seconds", |app| reads(app, "2s"))?;
            let (_, time) = label(&mut live.client.app, Expiry::Time).ok_or("no time")?;
            assert_eq!((time.top, time.right), (Val::Auto, Val::Auto));
            for text in [Some("1s"), None] {
                pass(&mut live, Duration::from_secs(1));
                assert_eq!(remaining(&mut live.client.app).as_deref(), text);
                let shown = label(&mut live.client.app, Expiry::Charges);
                assert_eq!(shown.is_some(), charges.is_some());
                if let Some((text, node)) = shown {
                    assert_eq!(text, "5");
                    assert_eq!((node.bottom, node.right), (Val::Auto, Val::Auto));
                }
            }
            assert!(worn(&mut live.client.app));
        }
        Ok(())
    })
}
