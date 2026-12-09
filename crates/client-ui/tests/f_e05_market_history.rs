use oteryn_client_ui::market::{
    CommandStatus, Intent, MarketPanel, MarketResponse, MarketView, apply_result,
    market::decode_reply, panel_text, request, table_selection,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const MATCHED: [u8; 16] = *b"matche\x7d-\x8frder-id";
const CANCELLED: [u8; 16] = *b"cancel\x7do\x8eder-uid";

// Fixed MARKET_V1 reply payloads. Each header contains code then action.
// Each row contains offer UUID, definition, side, amount, price, state and anonymity.
const OWN_BEFORE_CANCELLATION: &[u8] =
    b"\x08\x01\x20\x03\x1a\x1e\x0a\x10cancel\x7do\x8eder-uid\x10\x57\x18\x01\x20\x05\x28\x32\x30\x01\x38\x00";
const CREATED_AND_MATCHED: &[u8] = b"\x08\x01\x12\x10matche\x7d-\x8frder-id\x20\x05";
const CANCEL_ACK: &[u8] = b"\x08\x01\x20\x07";
const OWN_AFTER_CANCELLATION: &[u8] = b"\x08\x01\x20\x03";
const HISTORY_PAGE_ONE: &[u8] =
    b"\x08\x01\x20\x04\x1a\x1e\x0a\x10cancel\x7do\x8eder-uid\x10\x57\x18\x01\x20\x05\x28\x32\x30\x02\x38\x00";
const HISTORY_PAGE_TWO: &[u8] =
    b"\x08\x01\x20\x04\x1a\x1e\x0a\x10matche\x7d-\x8frder-id\x10\x57\x18\x01\x20\x02\x28\x28\x30\x02\x38\x00";

fn replay(panel: &mut MarketPanel, payload: &[u8]) -> TestResult {
    let reply = decode_reply(payload).map_err(|error| format!("{error:?}"))?;
    assert!(apply_result(
        panel,
        &MarketResponse {
            status: CommandStatus::Accepted,
            reply: Some(reply),
        },
    ));
    assert!(panel.pending.is_none());
    Ok(())
}

#[test]
fn matching_and_cancellation_keep_distinct_terminal_rows_across_history_pages() -> TestResult {
    let mut panel = MarketPanel {
        selected: true,
        definition: 87,
        amount: 2,
        price: 40,
        sell: false,
        ..Default::default()
    };
    assert_eq!(
        request(&mut panel, Intent::CreateOffer)
            .ok_or("create")?
            .0
            .action,
        5
    );
    replay(&mut panel, CREATED_AND_MATCHED)?;

    request(&mut panel, Intent::OwnOffers).ok_or("own offers")?;
    replay(&mut panel, OWN_BEFORE_CANCELLATION)?;
    assert_eq!(panel.view, MarketView::Own);
    let shown = [(CANCELLED, 87)];
    panel.selected_offer = Some(
        table_selection(&panel.rows, &shown, 0)
            .ok_or("open row")?
            .offer,
    );
    assert_eq!(
        request(&mut panel, Intent::CancelOffer)
            .ok_or("cancel")?
            .0
            .offer,
        CANCELLED
    );
    replay(&mut panel, CANCEL_ACK)?;
    assert_eq!(panel.selected_offer, None);
    request(&mut panel, Intent::Refresh).ok_or("refresh own offers")?;
    replay(&mut panel, OWN_AFTER_CANCELLATION)?;
    assert!(panel.rows.is_empty());

    assert_eq!(
        request(&mut panel, Intent::History)
            .ok_or("history")?
            .0
            .page,
        0
    );
    replay(&mut panel, HISTORY_PAGE_ONE)?;
    assert_eq!(panel.view, MarketView::History);
    let [row] = panel.rows.as_slice() else {
        return Err("expected one cancellation row".into());
    };
    assert_eq!(
        (row.offer, row.state, row.amount, row.price),
        (CANCELLED, 2, 5, 50)
    );
    let next = request(&mut panel, Intent::NextPage)
        .ok_or("next history page")?
        .0;
    assert_eq!((next.action, next.page), (4, 1));
    replay(&mut panel, HISTORY_PAGE_TWO)?;
    let [row] = panel.rows.as_slice() else {
        return Err("expected one matched row".into());
    };
    assert_eq!(
        (row.offer, row.state, row.amount, row.price),
        (MATCHED, 2, 2, 40)
    );
    assert!(table_selection(&panel.rows, &shown, 0).is_none());
    assert!(panel_text(&panel).contains("Market history\r\n"));
    assert!(panel_text(&panel).contains("Page 2 ·"));
    assert!(request(&mut panel, Intent::AcceptOffer).is_none());
    Ok(())
}
