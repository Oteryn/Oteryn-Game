use super::*;

#[test]
fn market_my_offers_shows_partial_settlement_after_catalogue_refusal() -> TestResult {
    partial_settlement_after_details_refusal(
        Kind::Catalogue(1),
        "market.tab.own",
        3,
        "Market metadata is unavailable",
    )
}

#[test]
fn market_history_shows_partial_settlement_after_book_refusal() -> TestResult {
    partial_settlement_after_details_refusal(
        Kind::Item(0),
        "market.tab.history",
        4,
        "Market unavailable right now. If you are trading, close the trade and try again.",
    )
}

#[test]
fn market_my_offers_reopen_keeps_settlement_notice_after_catalogue_refusal() -> TestResult {
    reopen_after_catalogue_refusal("market.tab.own", 3)
}

#[test]
fn market_history_reopen_keeps_settlement_notice_after_catalogue_refusal() -> TestResult {
    reopen_after_catalogue_refusal("market.tab.history", 4)
}

fn reopen_after_catalogue_refusal(tab: &str, action: u8) -> TestResult {
    let refusal = wire::Reply::Refused { code: 9 };
    let (mut app, mut commands, outbox, root) = setup_with_catalogue(&refusal)?;
    app.init_resource::<Time>()
        .init_resource::<super::super::refresh::Refresh>()
        .add_systems(Update, super::super::refresh::own.before(project));
    app.update();
    click(&mut app, tab)?;
    assert_eq!(command(&mut commands)?.action, action);
    partial_page(&outbox, action);
    app.update();
    let close = button(&mut app, root, Kind::Close)?;
    app.world_mut().trigger(Activate { entity: close });
    app.update();
    assert!(app.world().resource::<State>().root.is_none());

    super::super::open(&mut app.world_mut().non_send_mut::<HostOwner>());
    app.update();
    assert_eq!(command(&mut commands)?.action, action);
    let retry = feature(&mut commands)?;
    assert_eq!(
        wire::decode_query(&retry.payload).map_err(|error| format!("{error:?}"))?,
        MarketQuery::Catalogue {
            filter: Filter::default(),
            page: 0,
        }
    );
    partial_page(&outbox, action);
    app.update();
    outbox.bevy_market_reply(&retry, &result(&wire::Reply::Refused { code: 15 })?);
    app.update();

    assert_partial_page_visible(&mut app);
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Market refused: order book busy")
    );
    Ok(())
}

fn partial_settlement_after_details_refusal(
    kind: Kind,
    tab: &str,
    action: u8,
    expected_refusal: &str,
) -> TestResult {
    let (mut app, mut commands, outbox, root) = setup()?;
    let details = button(&mut app, root, kind)?;
    app.world_mut().trigger(Activate { entity: details });
    let details = feature(&mut commands)?;
    outbox.bevy_market_reply(&details, &result(&wire::Reply::Refused { code: 9 })?);
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == expected_refusal)
    );

    click(&mut app, tab)?;
    assert_eq!(command(&mut commands)?.action, action);
    partial_page(&outbox, action);
    app.update();
    assert_partial_page_visible(&mut app);
    Ok(())
}

fn partial_page(outbox: &Outbox, action: u8) {
    let mut offer = row();
    if action == 4 {
        offer.state = 2;
    }
    outbox.bevy_market_response(&MarketResponse {
        status: CommandStatus::Accepted,
        reply: Some(market::MarketReply {
            action,
            code: 15,
            offer: [0; 16],
            rows: vec![offer],
        }),
    });
}

fn assert_partial_page_visible(app: &mut App) {
    let mut captions = app.world_mut().query::<&Text>();
    assert!(
        captions
            .iter(app.world())
            .any(|text| text.0.contains("amount 5"))
    );
    assert!(
        captions
            .iter(app.world())
            .any(|text| { text.0 == "Expired offers are still settling. Refresh to check again." }),
        "the partial page must show its settlement notice after a details refusal"
    );
}
