//! An answer changes only the parts of the window that show something else.
use super::{
    purchase::{book, find, offer},
    *,
};
use bevy::ui::InteractionDisabled;

/// Asks for the open book again.
fn ask(
    app: &App,
    commands: &mut CommandsReceiver,
) -> Result<FeatureCommand, Box<dyn std::error::Error>> {
    let host = app.world().non_send::<HostOwner>();
    let link = &host.play.as_ref().ok_or("play")?.link;
    assert!(link.market_query(MarketQuery::Book {
        definition: 42,
        page: 0
    }));
    feature(commands)
}

/// The price of the first sell offer as the window shows it.
fn price(app: &App) -> Result<u64, Box<dyn std::error::Error>> {
    let state = app.world().resource::<State>();
    let shown = state.shown.as_ref().ok_or("panel")?;
    Ok(state.chosen(shown, 0).ok_or("offer")?.1.price)
}

#[test]
fn an_equal_book_keeps_the_buttons_and_a_new_one_changes_only_the_offers() -> TestResult {
    let (mut app, mut commands, outbox, _) = app()?;
    book(&mut app, &mut commands, &outbox)?;
    app.update();
    let all = |app: &mut App, names: &[&str]| {
        names
            .iter()
            .map(|name| find(app, name))
            .collect::<Result<Vec<_>, _>>()
    };
    const KEPT: [&str; 6] = [
        "market.body",
        "market.items_column",
        "market.page",
        "market.offer.accept.sell",
        "market.footer",
        "market.tab.own",
    ];
    // The switch of the form is drawn with the offers.
    const DRAWN: [&str; 1] = ["market.create.sell"];
    let kept = all(&mut app, &KEPT)?;
    let drawn = all(&mut app, &DRAWN)?;
    let accept = find(&mut app, "market.offer.accept.sell")?;
    let waits = |app: &App| app.world().get::<InteractionDisabled>(accept).is_some();
    assert!(!waits(&app));
    assert_eq!(price(&app)?, 100);
    for next in [100, 250] {
        let command = ask(&app, &mut commands)?;
        app.update();
        // The question stops the button where it is and takes no offer away.
        assert!(waits(&app));
        assert_eq!(price(&app)?, 100);
        assert_eq!(all(&mut app, &KEPT)?, kept);
        assert_eq!(all(&mut app, &DRAWN)?, drawn);
        let mut row = offer();
        row.price = next;
        outbox.bevy_market_reply(
            &command,
            &result(&wire::Reply::Book {
                definition: 42,
                page: 0,
                rows: vec![row],
                has_next: false,
                statistics: wire::Statistics {
                    definition: 42,
                    as_of_us: 2_592_000_000_000,
                    ..default()
                },
            })?,
        );
        app.update();
        assert!(!waits(&app));
        assert_eq!(price(&app)?, next);
        assert_eq!(all(&mut app, &KEPT)?, kept);
        assert_eq!(all(&mut app, &DRAWN)? == drawn, next == 100);
    }
    Ok(())
}
