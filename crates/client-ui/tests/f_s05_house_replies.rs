use oteryn_client_runtime::{
    house::{Action, CAPABILITY_HOUSE_AUCTION_ORDER_V1, HouseAclSelector},
    raw_feature::{CommandStatus, GatedCommandResult},
};
use oteryn_client_ui::house::{Panel, panel_text, query, read_acl, request};

const WORLD: [u8; 16] = [1, 1, 1, 1, 1, 1, 0x71, 1, 0x81, 1, 1, 1, 1, 1, 1, 1];
// HousePage: active auction for thais_1, rent 100, revision 7, ACL revision 3,
// current price 30, end timestamp 1000, and the player's maximum 50.
const AUCTION_PAGE: &[u8] = b"\x08\x01\x1a\x2f\x0a\x1coteryn:content.house.thais_1\x10\x02\x18\x64\x20\x07\x28\x00\x50\x03\x38\x1e\x40\xe8\x07\x48\x32";
const ACL_SNAPSHOT: &[u8; 24] = &[
    8, 1, 16, 9, 42, 18, 10, 16, 2, 2, 2, 2, 2, 2, 0x72, 2, 0x82, 2, 2, 2, 2, 2, 2, 2,
];

fn accepted(id: u64, payload: &[u8]) -> GatedCommandResult {
    GatedCommandResult {
        command_id: id,
        status: CommandStatus::Accepted,
        server_sequence: id,
        payload: payload.to_vec(),
    }
}

fn browse() -> Result<Panel, &'static str> {
    let mut panel = Panel::default();
    panel.admitted(WORLD, &[49, CAPABILITY_HOUSE_AUCTION_ORDER_V1]);
    panel.town = "oteryn:content.area.city.thais".into();
    let command = query(&mut panel, true)?;
    panel.apply(&command, &accepted(1, AUCTION_PAGE));
    Ok(panel)
}

#[test]
fn auction_reply_shows_rent_and_bid_refusal_preserves_catalogue() -> Result<(), &'static str> {
    let mut panel = browse()?;
    let [row] = panel.page.rows.as_slice() else {
        return Err("expected one auction row");
    };
    assert_eq!(row.house, "oteryn:content.house.thais_1");
    assert_eq!(
        (row.state, row.rent, row.revision, row.acl_revision),
        (2, 100, 7, 3)
    );
    assert_eq!(
        (row.price, row.ends, row.maximum, row.owned),
        (30, Some(1000), Some(50), false)
    );
    assert!(panel.auction_order);
    let text = panel_text(&panel);
    assert!(text.contains("rent 100, price 30"));
    assert!(text.contains("Auction ends (Unix ms): 1000; your maximum bid: 50"));

    let previous = panel.page.clone();
    let bid = request(&mut panel, Some(&Action::Bid(90)), false)?;
    // Accepted transport envelope, with business disposition InsufficientFunds.
    panel.apply(&bid, &accepted(2, &[8, 8, 16, 7]));
    assert_eq!(
        panel.feedback,
        "The server refused the action: insufficient funds"
    );
    assert_eq!(panel.page, previous);
    assert!(panel.pending.is_none());
    assert!(panel.committed_intent.is_none());
    Ok(())
}

#[test]
fn access_list_reply_refreshes_acl_revision_and_stale_write_preserves_it()
-> Result<(), &'static str> {
    let mut panel = browse()?;
    let read = read_acl(&mut panel, HouseAclSelector::Guest)?;
    panel.apply(&read, &accepted(2, ACL_SNAPSHOT));
    let snapshot = panel.acl_snapshot.as_ref().ok_or("missing ACL snapshot")?;
    let member = [2, 2, 2, 2, 2, 2, 0x72, 2, 0x82, 2, 2, 2, 2, 2, 2, 2];
    assert_eq!(snapshot.members, [member]);
    assert_eq!(snapshot.revision, 9);
    assert_eq!(panel.page.rows[0].acl_revision, 9);
    assert!(panel.feedback.starts_with("Access list loaded"));

    let write = request(&mut panel, Some(&Action::Guests(vec![])), false)?;
    // Conflict reports a newer server revision; the displayed ACL still needs reloading.
    panel.apply(&write, &accepted(3, &[8, 3, 16, 10]));
    assert_eq!(
        panel.feedback,
        "The server refused the action: catalogue changed; refresh before retrying"
    );
    assert_eq!(panel.page.rows[0].acl_revision, 9);
    assert_eq!(panel.acl_snapshot.as_ref().map(|acl| acl.revision), Some(9));
    assert!(panel.pending.is_none());
    Ok(())
}
