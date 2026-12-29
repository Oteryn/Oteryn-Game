use super::*;

#[test]
fn the_details_page_lists_server_prices_and_clears_stale_statistics() -> TestResult {
    let (mut app, mut commands, outbox, root) = app()?;
    app.init_resource::<InputFocus>()
        .insert_resource(Skins {
            buttons: source::ButtonImages {
                up: Handle::default(),
                down: Handle::default(),
            },
            checked: Handle::default(),
            unchecked: Handle::default(),
            frame: Handle::default(),
            inset: Handle::default(),
            font: Handle::default(),
        })
        .add_systems(Update, project);
    let select = button(&mut app, root, Kind::Item(0))?;
    app.world_mut().trigger(Activate { entity: select });
    let book = feature(&mut commands)?;
    let summary = wire::PriceSummary {
        trades: 2,
        units: 3,
        minimum: Some(100),
        maximum: Some(300),
        average: Some(200),
    };
    outbox.bevy_market_reply(
        &book,
        &result(&wire::Reply::Book {
            definition: 42,
            page: 0,
            rows: vec![],
            has_next: false,
            statistics: wire::Statistics {
                definition: 42,
                as_of_us: 2592000000000,
                since_us: 0,
                trades: 4,
                units: 6,
                minimum: Some(100),
                maximum: Some(300),
                average: Some(200),
                buy: summary.clone(),
                sell: summary,
            },
        })?,
    );
    app.update();
    assert!(find_named(&mut app, "market.offers.sell").is_ok());
    assert!(find_named(&mut app, "market.details").is_err());
    click_control(&mut app, "market.tab.details")?;
    assert!(find_named(&mut app, "market.offers.sell").is_err());
    let expected = [
        ("Required level", "30"),
        ("Number of Transactions", "2"),
        ("Highest Price", "300"),
        ("Average Price", "200"),
        ("Lowest Price", "100"),
        ("Number of Transactions", "2"),
        ("Highest Price", "300"),
        ("Average Price", "200"),
        ("Lowest Price", "100"),
    ];
    assert_eq!(lines(&mut app)?, expected.map(owned));
    outbox.bevy_market_reply(
        &feature(&mut commands)?,
        &result(&wire::Reply::Refused { code: 15 })?,
    );
    app.update();

    let host = app.world().non_send::<HostOwner>();
    assert!(
        host.play
            .as_ref()
            .ok_or("play")?
            .link
            .market_query(MarketQuery::Book {
                definition: 43,
                page: 0
            })
    );
    app.update();
    assert!(
        find_named(&mut app, "market.details").is_err()
            || lines(&mut app)?
                .iter()
                .all(|(name, _)| name != "Highest Price"),
        "the prices of the other item stay"
    );
    Ok(())
}

#[test]
fn the_details_page_lists_one_price_and_an_empty_side() -> TestResult {
    let (mut app, mut commands, outbox, root) = app()?;
    app.init_resource::<InputFocus>()
        .insert_resource(Skins {
            buttons: source::ButtonImages {
                up: Handle::default(),
                down: Handle::default(),
            },
            checked: Handle::default(),
            unchecked: Handle::default(),
            frame: Handle::default(),
            inset: Handle::default(),
            font: Handle::default(),
        })
        .add_systems(Update, project);
    let select = button(&mut app, root, Kind::Item(0))?;
    app.world_mut().trigger(Activate { entity: select });
    let book = feature(&mut commands)?;
    let price = 999999999999;
    outbox.bevy_market_reply(
        &book,
        &result(&wire::Reply::Book {
            definition: 42,
            page: 0,
            rows: vec![],
            has_next: false,
            statistics: wire::Statistics {
                definition: 42,
                as_of_us: 2592000000000,
                since_us: 0,
                trades: 1,
                units: 1,
                minimum: Some(price),
                maximum: Some(price),
                average: Some(price),
                buy: wire::PriceSummary {
                    trades: 1,
                    units: 1,
                    minimum: Some(price),
                    maximum: Some(price),
                    average: Some(price),
                },
                sell: wire::PriceSummary::default(),
            },
        })?,
    );
    app.update();
    click_control(&mut app, "market.tab.details")?;
    let expected = [
        ("Required level", "30"),
        ("Number of Transactions", "1"),
        ("Highest Price", "999,999,999,999"),
        ("Average Price", "999,999,999,999"),
        ("Lowest Price", "999,999,999,999"),
        ("Number of Transactions", "0"),
        ("Highest Price", "-"),
        ("Average Price", "-"),
        ("Lowest Price", "-"),
    ];
    assert_eq!(lines(&mut app)?, expected.map(owned));
    let command = feature(&mut commands)?;
    outbox.bevy_market_reply(
        &command,
        &result(&wire::Reply::Statistics(wire::Statistics {
            definition: 42,
            as_of_us: 2592000000000,
            ..default()
        }))?,
    );
    app.update();
    assert!(
        lines(&mut app)?
            .iter()
            .skip(1)
            .all(|(_, value)| value == "0" || value == "-"),
        "the newer answer has no completed trade"
    );
    Ok(())
}

fn owned((name, value): (&str, &str)) -> (String, String) {
    (name.to_owned(), value.to_owned())
}

/// The lines of the Details page that have a name and a value.
fn lines(app: &mut App) -> Result<Vec<(String, String)>, Box<dyn std::error::Error>> {
    let page = find_named(app, "market.details")?;
    let world = app.world();
    let children = |entity| {
        world
            .get::<Children>(entity)
            .into_iter()
            .flat_map(|children| children.iter())
    };
    let text = |entity| world.get::<Text>(entity).map(|text| text.0.clone());
    Ok(children(page)
        .filter_map(|line| {
            let mut parts = children(line).filter_map(text);
            Some((parts.next()?, parts.next()?))
        })
        .collect())
}
