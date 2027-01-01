use super::*;
#[test]
fn market_panel_builds_requests_and_surfaces_refusals() -> Result<(), &'static str> {
    let mut panel = MarketPanel {
        selected: true,
        definition: 42,
        ..MarketPanel::default()
    };
    let command = request(&mut panel, Intent::Browse).ok_or("valid browse")?;
    assert_eq!(command.0.action, 2);
    let response = MarketResponse {
        status: CommandStatus::Accepted,
        reply: Some(market::MarketReply {
            action: 2,
            code: 12,
            offer: [0; 16],
            rows: vec![],
        }),
    };
    assert!(!apply_result(&mut panel, &response));
    assert!(panel_text(&panel).contains("Premium required"));
    Ok(())
}

#[test]
fn market_form_validates_without_partial_updates_and_projects_total() {
    let mut panel = MarketPanel::default();
    assert!(edit_details(&mut panel, "42", "3", "100", false, true));
    assert_eq!((panel.definition, panel.amount, panel.price), (42, 3, 100));
    assert!(panel_text(&panel).contains("Total: 300"));
    assert!(!edit_details(&mut panel, "0", "3", "100", true, false));
    assert_eq!(panel.definition, 42);
}

#[test]
fn market_open_and_pages_use_valid_queries() -> Result<(), &'static str> {
    let mut panel = MarketPanel {
        selected: true,
        ..Default::default()
    };
    assert_eq!(
        request(&mut panel, Intent::Refresh)
            .ok_or("wares")?
            .0
            .action,
        1
    );
    panel.pending = None;
    panel.definition = 42;
    assert_eq!(
        request(&mut panel, Intent::NextPage).ok_or("page")?.0.page,
        1
    );
    Ok(())
}

#[test]
fn market_server_early_refusal_keeps_reason_and_clears_pending() -> Result<(), &'static str> {
    let mut panel = MarketPanel {
        selected: true,
        definition: 42,
        ..Default::default()
    };
    request(&mut panel, Intent::Browse).ok_or("browse")?;
    assert!(!apply_result(
        &mut panel,
        &MarketResponse {
            status: CommandStatus::Accepted,
            reply: Some(market::MarketReply {
                action: 0,
                code: 11,
                offer: [0; 16],
                rows: vec![]
            }),
        }
    ));
    assert!(panel.pending.is_none());
    assert!(panel_text(&panel).contains("no depot locker"));
    Ok(())
}

#[test]
fn market_refusal_in_current_state_suggests_closing_an_open_trade() -> Result<(), &'static str> {
    let mut panel = MarketPanel {
        selected: true,
        definition: 42,
        ..Default::default()
    };
    request(&mut panel, Intent::Browse).ok_or("browse")?;

    assert!(!apply_result(
        &mut panel,
        &MarketResponse {
            status: CommandStatus::Accepted,
            reply: Some(market::MarketReply {
                action: 0,
                code: 9,
                offer: [0; 16],
                rows: vec![],
            }),
        }
    ));
    assert!(panel.pending.is_none());
    assert!(panel_text(&panel).contains(
        "Market unavailable right now. If you are trading, close the trade and try again."
    ));
    Ok(())
}

#[test]
fn wares_returns_from_item_book_and_keeps_refresh_and_paging_on_wares() -> Result<(), &'static str>
{
    let mut panel = MarketPanel {
        selected: true,
        definition: 42,
        page: 3,
        ..Default::default()
    };
    assert_eq!(
        request(&mut panel, Intent::Wares).ok_or("wares")?.0.action,
        1
    );
    assert!(apply_result(
        &mut panel,
        &MarketResponse {
            status: CommandStatus::Accepted,
            reply: Some(market::MarketReply {
                action: 1,
                code: 1,
                offer: [0; 16],
                rows: vec![]
            }),
        }
    ));
    assert_eq!(panel.definition, 0);
    assert_eq!(
        request(&mut panel, Intent::NextPage)
            .ok_or("next")?
            .0
            .action,
        1
    );
    // The page moves with the reply that fills it.
    assert_eq!(panel.page, 0);
    assert!(apply_result(
        &mut panel,
        &MarketResponse {
            status: CommandStatus::Accepted,
            reply: Some(market::MarketReply {
                action: 1,
                code: 1,
                offer: [0; 16],
                rows: vec![]
            }),
        }
    ));
    let refresh = request(&mut panel, Intent::Refresh).ok_or("refresh")?;
    assert_eq!(
        (refresh.0.action, refresh.0.definition, refresh.0.page),
        (1, 0, 1)
    );
    Ok(())
}

#[test]
fn market_page_statistics_keep_items_and_sides_separate() {
    let mut p = MarketPanel {
        selected: true,
        definition: 42,
        ..Default::default()
    };
    for (definition, side, amount, price) in [
        (42, 1, 2, 10),
        (42, 1, 3, 20),
        (42, 2, 4, 30),
        (7, 1, 8, 999),
    ] {
        p.rows.push(market::MarketRow {
            offer: [1; 16],
            definition,
            side,
            amount,
            price,
            state: 1,
            expires_at_us: None,
            occurred_at_us: None,
            holder_name: None,
            anonymous: false,
        });
    }
    let text = panel_text(&p);
    assert!(text.contains("Loaded page buy: 2 offers, 5 units, price 10–20, weighted average 16"));
    assert!(text.contains("Loaded page sell: 1 offers, 4 units, price 30–30, weighted average 30"));
    assert!(text.contains("Statistics cover the loaded item page"));
}

#[test]
fn t124_market_distinguishes_completed_30_day_statistics_from_loaded_quotes()
-> Result<(), Box<dyn std::error::Error>> {
    let panel = MarketPanel {
        selected: true,
        definition: 42,
        ..Default::default()
    };
    assert!(panel_text(&panel).contains("30-day completed trades"));
    Ok(())
}

#[test]
fn t124_changing_item_invalidates_offer_selection() -> Result<(), Box<dyn std::error::Error>> {
    let mut panel = MarketPanel {
        definition: 42,
        selected_offer: Some([7; 16]),
        ..Default::default()
    };
    assert!(edit_details(&mut panel, "43", "1", "10", true, false));
    assert!(panel.selected_offer.is_none());
    Ok(())
}

#[test]
fn t124_table_selection_preserves_displayed_identity_after_reorder_and_removal()
-> Result<(), &'static str> {
    let first = market::MarketRow {
        offer: [1; 16],
        definition: 42,
        side: 1,
        amount: 1,
        price: 100,
        state: 1,
        expires_at_us: None,
        occurred_at_us: None,
        holder_name: None,
        anonymous: false,
    };
    let other = market::MarketRow {
        offer: [2; 16],
        price: 200,
        ..first.clone()
    };
    let shown = vec![
        (first.offer, first.definition),
        (other.offer, other.definition),
    ];
    let rows = vec![other.clone(), first.clone()];
    assert_eq!(
        table_selection(&rows, &shown, 0)
            .ok_or("retained offer")?
            .offer,
        first.offer
    );
    assert!(table_selection(&[other], &shown, 0).is_none());
    assert!(table_selection(&rows, &shown, 2).is_none());
    Ok(())
}

#[test]
fn row_presents_utc_dates_and_only_public_holders() {
    let mut row = market::MarketRow {
        offer: [1; 16],
        definition: 42,
        side: 2,
        amount: 1,
        price: 100,
        state: 1,
        expires_at_us: Some(1_704_067_200_000_000),
        occurred_at_us: None,
        holder_name: Some("Evo Knight".to_owned()),
        anonymous: false,
    };
    assert!(row_text(&row).contains("2024-01-01 00:00:00 UTC"));
    assert!(row_text(&row).contains("Evo Knight"));
    row.anonymous = true;
    row.expires_at_us = None;
    row.occurred_at_us = Some(1_704_067_201_000_000);
    row.state = 2;
    assert!(!row_text(&row).contains("Evo Knight"));
    assert!(row_text(&row).contains("2024-01-01 00:00:01 UTC"));
}

#[test]
fn market_partial_history_keeps_settled_rows_and_requests_refresh() -> Result<(), &'static str> {
    let mut panel = MarketPanel {
        selected: true,
        ..MarketPanel::default()
    };
    request(&mut panel, Intent::History).ok_or("history request")?;
    let row = market::MarketRow {
        offer: [1; 16],
        definition: 42,
        side: 2,
        amount: 1,
        price: 100,
        state: 2,
        expires_at_us: None,
        occurred_at_us: None,
        holder_name: None,
        anonymous: false,
    };
    assert!(apply_result(
        &mut panel,
        &MarketResponse {
            status: CommandStatus::Accepted,
            reply: Some(market::MarketReply {
                action: 4,
                code: 15,
                offer: [0; 16],
                rows: vec![row.clone()],
            }),
        }
    ));
    assert_eq!(panel.rows, vec![row]);
    assert!(panel_text(&panel).contains("still settling"));
    assert_eq!(
        request(&mut panel, Intent::Refresh)
            .ok_or("refresh")?
            .0
            .action,
        4
    );
    Ok(())
}

#[test]
fn market_detail_book_shows_typed_depot_refusal() -> Result<(), String> {
    let mut panel = MarketPanel {
        selected: true,
        ..Default::default()
    };
    let command = details::request(
        &mut panel,
        details::Query::Book {
            definition: 42,
            page: 0,
        },
    )
    .ok_or("book request")?;
    let payload =
        oteryn_client_runtime::market::market_details::encode_reply(&details::Reply::Refused {
            code: 11,
        })
        .map_err(|error| format!("{error:?}"))?;
    assert!(!details::apply(
        &mut panel,
        &command,
        CommandStatus::Accepted,
        &payload
    ));
    assert!(panel.details.pending.is_none());
    assert_eq!(
        panel.details.feedback,
        Some("Market refused: no depot locker")
    );
    Ok(())
}

#[test]
fn market_detail_queries_distinguish_metadata_refusal_and_statistics_throttle() -> Result<(), String>
{
    use oteryn_client_runtime::market::market_details::{STATISTICS_RATE_LIMITED, encode_reply};

    let mut panel = MarketPanel {
        selected: true,
        ..Default::default()
    };
    for (query, code, feedback) in [
        (
            details::Query::Catalogue {
                filter: Default::default(),
                page: 0,
            },
            9,
            "Market metadata is unavailable",
        ),
        (
            details::Query::Statistics { definition: 42 },
            STATISTICS_RATE_LIMITED,
            "Too many market statistics requests. Please wait and try again.",
        ),
    ] {
        let command = details::request(&mut panel, query).ok_or("detail request")?;
        let payload = encode_reply(&details::Reply::Refused { code })
            .map_err(|error| format!("{error:?}"))?;
        assert!(!details::apply(
            &mut panel,
            &command,
            CommandStatus::Accepted,
            &payload
        ));
        assert_eq!(panel.details.feedback, Some(feedback));
        assert!(panel.details.pending.is_none());
    }
    Ok(())
}

fn market_reply(action: u8, code: u8) -> MarketResponse {
    MarketResponse {
        status: CommandStatus::Accepted,
        reply: Some(market::MarketReply {
            action,
            code,
            offer: [0; 16],
            rows: vec![],
        }),
    }
}

#[test]
fn a_refused_or_unsent_page_read_leaves_the_shown_page_number() -> Result<(), &'static str> {
    let mut panel = MarketPanel {
        selected: true,
        view: MarketView::Own,
        ..Default::default()
    };
    let next = request(&mut panel, Intent::NextPage).ok_or("next")?;
    assert_eq!(next.0.page, 1);
    apply_result(&mut panel, &market_reply(3, 15 + 1));
    assert_eq!(panel.page, 0);
    let next = request(&mut panel, Intent::NextPage).ok_or("next")?;
    panel.cancel_send(&next);
    assert_eq!(panel.page, 0);
    request(&mut panel, Intent::NextPage).ok_or("next")?;
    assert!(apply_result(&mut panel, &market_reply(3, 1)));
    assert_eq!(panel.page, 1);
    Ok(())
}

#[test]
fn an_activity_reset_keeps_the_negotiated_forge_tier_filter() {
    let mut panel = MarketPanel::default();
    panel.details.presentation_selected = true;
    panel.reset_activity_scope();
    assert!(panel.details.presentation_selected);
}

#[test]
fn a_refused_legacy_book_does_not_keep_another_listings_page() -> Result<(), &'static str> {
    let mut panel = MarketPanel {
        selected: true,
        view: MarketView::Own,
        page: 2,
        ..Default::default()
    };
    let command = panel.request_legacy_book(42).ok_or("book")?;
    assert_eq!(command.0.page, 0);
    apply_result(&mut panel, &market_reply(2, 16));
    assert_eq!(panel.page, 0);
    Ok(())
}

/// An offer sold in part between two reads of the book shows what is left of it.
#[test]
fn a_later_page_corrects_the_amount_of_a_shown_offer() -> Result<(), String> {
    use oteryn_client_runtime::market::market_details::encode_reply;
    let mut offer = [7; 16];
    offer[6] = 0x70;
    offer[8] = 0x80;
    let row = |amount| market::MarketRow {
        expires_at_us: None,
        occurred_at_us: None,
        holder_name: None,
        offer,
        definition: 42,
        side: 2,
        amount,
        price: 100,
        state: 1,
        anonymous: false,
    };
    let mut panel = MarketPanel {
        selected: true,
        ..Default::default()
    };
    for (page, amount) in [(0, 9), (1, 4)] {
        let query = details::Query::Book {
            definition: 42,
            page,
        };
        let command = details::request(&mut panel, query).ok_or("book request")?;
        let payload = encode_reply(&details::Reply::Book {
            definition: 42,
            page,
            rows: vec![row(amount)],
            statistics: details::Statistics {
                definition: 42,
                as_of_us: 2_592_000_000_000,
                ..Default::default()
            },
            has_next: page == 0,
        })
        .map_err(|error| format!("{error:?}"))?;
        details::apply(&mut panel, &command, CommandStatus::Accepted, &payload);
    }
    assert_eq!(panel.page, 1);
    assert_eq!(panel.rows, vec![row(4)]);
    Ok(())
}
