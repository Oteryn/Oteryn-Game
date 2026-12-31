//! Reads that run without a click of the player, and the change that follows one of them.
use super::*;
use oteryn_client_runtime::{inventory::ItemHandle, raw_feature::house_wrap as wire};

#[test]
fn the_creature_list_and_the_offer_details_are_read_again_after_a_refused_logout()
-> Result<(), String> {
    with_driver(|| {
        check_rows(vec![
            Row {
                name: "bestiary list",
                prepare: |link, _| {
                    lock(&link.mailbox).properties.charm_progression.selected = true;
                },
                issue: |link, _, _| {
                    let _ = link.bestiary_index_request();
                },
            },
            Row {
                name: "market item details",
                prepare: |link, _| {
                    let mut mailbox = lock(&link.mailbox);
                    mailbox.discovery.inspection.selected = true;
                    mailbox.market.open = true;
                },
                issue: |link, _, _| link.market_describe(3031),
            },
        ])
    })
}

/// The answer to the first read of the clicked item is here, so the change is due.
fn wrap_is_due(link: &PlayLink) {
    let mut mailbox = lock(&link.mailbox);
    let panel = &mut mailbox.properties.house_furniture_wrap;
    panel.selected = true;
    panel.handles_selected = true;
    panel.direct = true;
    panel.clicked = Some(ItemHandle::MIN);
    panel.handles = vec![Some(ItemHandle::MIN)];
    panel.catalogue = Some(wire::Catalogue {
        page: 0,
        more: false,
        acl_revision: 4,
        position: [10, 20, 7],
        entries: vec![wire::CatalogueEntry {
            item: [7; 16],
            revision: 1,
            action: wire::Action::Wrap,
            name: "oven".into(),
        }],
    });
}

/// `Dropped` tells the player to try again, so the wrap must not go out by itself.
#[test]
fn a_wrap_dropped_by_a_refused_logout_waits_for_a_new_click() -> Result<(), String> {
    with_driver(|| {
        for window in WINDOWS {
            let fixture = Fixture::new();
            wrap_is_due(&fixture.link);
            fixture.refuse_around(window, |f| f.link.pump_direct_wrap())?;
            let told = lock(&fixture.link.mailbox).world_context.feedback.is_some();
            if !told {
                return Err(format!("{window:?}: the player is not told"));
            }
            fixture.link.pump_direct_wrap();
            if let Ok(command) = fixture.next() {
                return Err(format!("{window:?}: sent by itself: {command:?}"));
            }
            if !fixture.link.wrap_item(ItemHandle::MIN) || fixture.next().is_err() {
                return Err(format!("{window:?}: a new click sends nothing"));
            }
        }
        Ok(())
    })
}
