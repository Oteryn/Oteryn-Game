//! The player withdraws from a chosen box and page, over the whole client.
use super::*;
use crate::bevy_shell::click_harness::{
    Client, SIZES, TestResult, player_keys::button_captioned, scenario,
};
use oteryn_client_runtime::depot::DepotEntry;
use oteryn_session::DepotIntent;

/// A page of box contents whose ordinals differ from the rows they are shown in.
fn page(box_number: u8, page: u32, entries: &[(u64, u32, u32)]) -> DepotReply {
    DepotReply {
        outcome: DepotOutcome::Opened,
        town: Some(2),
        box_number,
        page,
        total: 34,
        entries: entries
            .iter()
            .map(|(ordinal, definition, count)| DepotEntry {
                ordinal: *ordinal,
                definition: *definition,
                count: *count,
            })
            .collect(),
    }
}

fn depot(client: &mut Client) -> TestResult<DepotIntent> {
    client.command("depot", |command| match command {
        PlayCommand::Depot(intent, None) => Some(intent),
        _ => None,
    })
}

#[test]
fn clicking_box_page_and_row_withdraws_that_stack() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                outbox.bevy_depot_initialize(true);
                Ok(())
            })?;
            client.drain();
            client.link()?.open_depot();
            let opened = depot(&mut client)?;
            assert_eq!((opened.box_number, opened.page), (1, 0));
            client
                .outbox
                .bevy_depot_result(Some(page(1, 0, &[(11, 101, 1), (12, 102, 1)])));

            client.click("Box 3", |app| button_captioned(app, "Box 3"))?;
            let boxed = depot(&mut client)?;
            assert_eq!(
                (boxed.box_number, boxed.page, boxed.action),
                (3, 0, DepotAction::Browse)
            );
            client
                .outbox
                .bevy_depot_result(Some(page(3, 0, &[(31, 301, 1), (32, 302, 1)])));

            client.click("Next", |app| button_captioned(app, "Next"))?;
            let turned = depot(&mut client)?;
            assert_eq!(
                (turned.box_number, turned.page, turned.action),
                (3, 1, DepotAction::Browse)
            );
            client
                .outbox
                .bevy_depot_result(Some(page(3, 1, &[(75, 401, 4), (77, 402, 5)])));

            let name = item_facts::label(&item_facts::Names::default(), 401);
            let row = format!("{name} ×4 — withdraw stack");
            let row = row.as_str();
            client.click(row, |app| button_captioned(app, row))?;
            assert_eq!(
                depot(&mut client)?,
                DepotIntent {
                    town: Some(2),
                    box_number: 3,
                    page: 1,
                    action: DepotAction::Withdraw(75),
                }
            );
        }
        Ok(())
    })
}

/// The locker of the original client leads from its depot to the stash and to the search.
#[test]
fn the_depot_leads_to_the_stash_and_to_the_search() -> TestResult {
    use crate::bevy_shell::click_harness::options_page::named;

    scenario(|| {
        for (button, window) in [
            ("Supply Stash", "stash.panel"),
            ("Search Locker", "locker_search.panel"),
        ] {
            let mut client = Client::new(SIZES[0], |_, outbox| {
                outbox.bevy_depot_initialize(true);
                outbox.bevy_depot_search_initialize();
                Ok(())
            })?;
            client.drain();
            client.link()?.open_depot();
            depot(&mut client)?;
            client
                .outbox
                .bevy_depot_result(Some(page(1, 0, &[(11, 101, 1)])));
            client.click(button, |app| button_captioned(app, button))?;
            client.wait(window, |app| {
                named(app, window).is_some() && named(app, "Depot").is_none()
            })?;
        }
        Ok(())
    })
}
