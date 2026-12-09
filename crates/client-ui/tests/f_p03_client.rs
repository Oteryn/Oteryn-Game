use oteryn_client_ui::prey::{
    CommandStatus, Intent, PreyPanel, PreyResponse, apply_result, panel_text, prey, request,
    slot_text,
};

// Wire-format fixtures for a refused Pick Again whose following Query observes expiry.
// The draft uses hand-encoded payloads pending capture from the PostgreSQL dispatch route.
const ACTIVE_OFFER_PAGE: &[u8] = &[
    0x08, 0x00, 0x10, 0x00, 0x1a, 0x2c, 0x08, 0x01, 0x10, 0x02, 0x22, 0x13, 0x6f, 0x74, 0x65, 0x72,
    0x79, 0x6e, 0x3a, 0x63, 0x72, 0x65, 0x61, 0x74, 0x75, 0x72, 0x65, 0x2e, 0x72, 0x61, 0x74, 0x28,
    0x01, 0x30, 0x02, 0x38, 0x09, 0x40, 0xe4, 0x37, 0x48, 0x00, 0x50, 0x00, 0x58, 0x01, 0x60, 0x01,
    0x68, 0x01, 0x20, 0x09, 0x28, 0x00, 0x32, 0x1a, 0x0a, 0x13, 0x6f, 0x74, 0x65, 0x72, 0x79, 0x6e,
    0x3a, 0x63, 0x72, 0x65, 0x61, 0x74, 0x75, 0x72, 0x65, 0x2e, 0x72, 0x61, 0x74, 0x10, 0x84, 0x07,
    0x18, 0x00,
];
const EXPIRED_QUERY: &[u8] = &[
    0x08, 0x00, 0x10, 0x00, 0x1a, 0x30, 0x08, 0x01, 0x10, 0x01, 0x1a, 0x18, 0x6f, 0x74, 0x65, 0x72,
    0x79, 0x6e, 0x3a, 0x63, 0x72, 0x65, 0x61, 0x74, 0x75, 0x72, 0x65, 0x2e, 0x63, 0x61, 0x76, 0x65,
    0x5f, 0x72, 0x61, 0x74, 0x28, 0x00, 0x30, 0x00, 0x38, 0x00, 0x40, 0x00, 0x48, 0x00, 0x50, 0x00,
    0x58, 0x01, 0x60, 0x01, 0x68, 0x01, 0x20, 0x09, 0x28, 0x00,
];
const REFRESHED_OFFER_PAGE: &[u8] = &[
    0x08, 0x00, 0x10, 0x00, 0x1a, 0x30, 0x08, 0x01, 0x10, 0x01, 0x1a, 0x18, 0x6f, 0x74, 0x65, 0x72,
    0x79, 0x6e, 0x3a, 0x63, 0x72, 0x65, 0x61, 0x74, 0x75, 0x72, 0x65, 0x2e, 0x63, 0x61, 0x76, 0x65,
    0x5f, 0x72, 0x61, 0x74, 0x28, 0x00, 0x30, 0x00, 0x38, 0x00, 0x40, 0x00, 0x48, 0x00, 0x50, 0x00,
    0x58, 0x01, 0x60, 0x01, 0x68, 0x01, 0x20, 0x09, 0x28, 0x00, 0x32, 0x1f, 0x0a, 0x18, 0x6f, 0x74,
    0x65, 0x72, 0x79, 0x6e, 0x3a, 0x63, 0x72, 0x65, 0x61, 0x74, 0x75, 0x72, 0x65, 0x2e, 0x63, 0x61,
    0x76, 0x65, 0x5f, 0x72, 0x61, 0x74, 0x10, 0x94, 0x0a, 0x18, 0x00, 0x32, 0x1a, 0x0a, 0x13, 0x6f,
    0x74, 0x65, 0x72, 0x79, 0x6e, 0x3a, 0x63, 0x72, 0x65, 0x61, 0x74, 0x75, 0x72, 0x65, 0x2e, 0x72,
    0x61, 0x74, 0x10, 0x84, 0x07, 0x18, 0x00,
];
const CREATURE: &str = "oteryn:creature.rat";
const QUOTE: u64 = 900;
const NEW_CREATURE: &str = "oteryn:creature.cave_rat";
const NEW_QUOTE: u64 = 1300;

#[test]
fn refused_paid_prey_pick_applies_server_expiry_and_refreshes_the_displayed_quote()
-> Result<(), Box<dyn std::error::Error>> {
    let mut panel = PreyPanel {
        selected: true,
        ..PreyPanel::default()
    };
    let refresh = request(&mut panel, Intent::Refresh).ok_or("initial state request")?;
    assert!(apply_result(
        &mut panel,
        &PreyResponse {
            request: refresh,
            status: CommandStatus::Accepted,
            payload: ACTIVE_OFFER_PAGE.to_vec(),
            current: None,
        },
    ));
    let offered = Intent::OfferedToday {
        slot: 1,
        after: String::new(),
    };
    let page = request(&mut panel, offered.clone()).ok_or("initial offers request")?;
    assert!(apply_result(
        &mut panel,
        &PreyResponse {
            request: page,
            status: CommandStatus::Accepted,
            payload: ACTIVE_OFFER_PAGE.to_vec(),
            current: None,
        }
    ));
    let active = panel.slot(1).ok_or("active Prey slot")?.clone();
    assert_eq!(active.selected, CREATURE);
    assert_eq!(active.hunting_seconds, 7140);
    assert!(slot_text(&active).contains("119 min"));
    let row = panel
        .offered_today
        .iter()
        .position(|row| row.creature == CREATURE)
        .ok_or("active creature quote")?;
    assert_eq!(panel.offered_today[row].occupied_slot, 0);
    assert!(
        !panel
            .offered_today
            .iter()
            .any(|offer| offer.creature == NEW_CREATURE)
    );
    let quote = panel.confirm_offer(row).ok_or("confirm quoted creature")?;
    assert_eq!(quote.price_gold, QUOTE);

    let pick = request(&mut panel, Intent::ConfirmPickAgain(quote)).ok_or("Pick Again request")?;
    assert_eq!(
        pick,
        prey::Request::PickAgain {
            slot: 1,
            creature: CREATURE.into(),
            expected_price_gold: QUOTE,
        }
    );
    assert_eq!(panel.slot(1), Some(&active));
    assert_eq!(panel.offered_today[row].price_gold, QUOTE);
    assert_eq!(panel.offered_today[row].occupied_slot, 0);

    assert!(apply_result(
        &mut panel,
        &PreyResponse {
            request: pick,
            status: CommandStatus::Rejected,
            payload: Vec::new(),
            current: Some(EXPIRED_QUERY.to_vec()),
        }
    ));
    assert_eq!(
        panel_text(&panel),
        "The server refused this action; refresh the list before trying again."
    );
    let expired = panel.slot(1).ok_or("expired Prey slot")?;
    assert_eq!(expired.state, 1);
    assert!(expired.selected.is_empty());
    assert_eq!(expired.hunting_seconds, 0);
    assert!(slot_text(expired).contains("Choose a creature"));
    assert!(panel.offered_today.is_empty());
    assert!(panel.confirmation.is_none());
    assert!(panel.pending.is_none());

    let page = request(&mut panel, offered).ok_or("refresh offers request")?;
    assert!(apply_result(
        &mut panel,
        &PreyResponse {
            request: page,
            status: CommandStatus::Accepted,
            payload: REFRESHED_OFFER_PAGE.to_vec(),
            current: None,
        }
    ));
    assert_eq!(
        panel.slot(1).ok_or("refreshed Prey slot")?.hunting_seconds,
        0
    );
    let row = panel
        .offered_today
        .iter()
        .position(|row| row.creature == NEW_CREATURE)
        .ok_or("new creature quote")?;
    assert_eq!(panel.offered_today[row].occupied_slot, 0);
    let quote = panel
        .confirm_offer(row)
        .ok_or("refreshed quote confirmation")?;
    assert_eq!(quote.price_gold, NEW_QUOTE);
    Ok(())
}
