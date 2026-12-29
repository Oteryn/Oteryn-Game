//! The VIP list sorted and without its offline contacts, chosen in its right-click menu.
use super::batch13_edit_wire::{ALICE, BOB, list, plain, reveal, vip_list};
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, options_page::named, scenario},
    game_ui::live_client_tests::Live,
};
use oteryn_session::test_support::wire::{
    chat,
    vip_presence::{self, PresenceBatch, PresenceEntry, Status},
};

/// The contacts that the list shows, from top to bottom.
fn shown(app: &mut App) -> Vec<u64> {
    let world = app.world_mut();
    let rows: Vec<Entity> = world
        .query_filtered::<&Children, With<List>>()
        .iter(world)
        .flat_map(|children| children.iter())
        .collect();
    rows.into_iter()
        .filter(|row| {
            world
                .get::<Node>(*row)
                .is_some_and(|node| node.display != Display::None)
        })
        .filter_map(|row| world.get::<Row>(row).map(|row| row.entry))
        .collect()
}

fn expect(live: &mut Live, what: &str, rows: &[u64]) -> TestResult {
    let mut seen = Vec::new();
    live.client
        .wait(what, |app| {
            seen = shown(app);
            seen == rows
        })
        .map_err(|error| format!("{error}: {seen:?}").into())
}

/// The server's whole VIP status list, which creates `revision` of the chat domain.
fn publish(live: &mut Live, revision: u64, alice: Status, bob: Status) -> TestResult {
    let entries = [(ALICE, "Alice", alice), (BOB, "Bob", bob)]
        .into_iter()
        .map(|(entry, name, status)| PresenceEntry {
            entry,
            name: name.into(),
            status,
            announce: false,
            confirmed_for_ms: if status == Status::Online {
                vip_presence::CONFIRMED_FOR_MS
            } else {
                0
            },
            channel: None,
        })
        .collect();
    let payload =
        vip_presence::encode(&PresenceBatch { entries }).map_err(|error| format!("{error:?}"))?;
    live.server.push(
        chat::STATE_DOMAIN_CHAT,
        revision - 1,
        vip_presence::DELTA_TYPE_VIP_PRESENCE_V1,
        &payload,
    )
}

/// Right-clicks the free part of the list and waits for its menu.
pub(super) fn open_list_menu(live: &mut Live) -> TestResult {
    let free = |app: &mut App| {
        let world = app.world_mut();
        world
            .query_filtered::<Entity, With<List>>()
            .iter(world)
            .next()
    };
    let client = &mut live.client;
    reveal(client, "the list", free)?;
    // The rows of the group and of two contacts cover the middle of the list.
    client.player_right_click_low("the list", free)?;
    let mut seen = None;
    client
        .wait("the open menu", |app| {
            seen = named(app, "vip.list_menu")
                .and_then(|menu| app.world().get::<Node>(menu))
                .map(|node| node.display);
            seen == Some(Display::Flex)
        })
        .map_err(|error| {
            format!(
                "{error}: {seen:?}, the menu of a contact {:?}",
                named(&mut client.app, "vip.menu")
            )
        })?;
    reveal(client, "the menu", |app| named(app, "vip.list_menu"))
}

/// Opens the menu of the list on its free part below the rows and clicks the entry.
pub(super) fn list_menu(live: &mut Live, entry: &str) -> TestResult {
    open_list_menu(live)?;
    live.client.click_scrolled(entry, |app| named(app, entry))
}

/// OTClient's `sortBy` and `hideOffline` of `game_viplist`: online contacts come first in the
/// status order, and a hidden contact comes back with its login.
#[test]
fn the_list_menu_sorts_the_contacts_and_hides_the_offline_ones() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = vip_list(size, &list(&[&plain(ALICE, "Alice"), &plain(BOB, "Bob")]))?;
            publish(&mut live, 1, Status::Offline, Status::Online)?;
            expect(&mut live, "the status order", &[BOB, ALICE])?;
            // Both contacts have the same icon, so the names decide that order too.
            for by in ["the icon order", "the name order"] {
                list_menu(&mut live, "vip.sort")?;
                expect(&mut live, by, &[ALICE, BOB])?;
            }
            list_menu(&mut live, "vip.sort")?;
            expect(&mut live, "the status order again", &[BOB, ALICE])?;

            list_menu(&mut live, "vip.hide_offline")?;
            expect(&mut live, "Bob alone", &[BOB])?;
            publish(&mut live, 2, Status::Online, Status::Online)?;
            expect(&mut live, "Alice after her login", &[ALICE, BOB])?;
            publish(&mut live, 3, Status::Online, Status::Offline)?;
            expect(&mut live, "Alice alone", &[ALICE])?;
            list_menu(&mut live, "vip.hide_offline")?;
            expect(&mut live, "the offline contact back", &[ALICE, BOB])?;
        }
        Ok(())
    })
}
