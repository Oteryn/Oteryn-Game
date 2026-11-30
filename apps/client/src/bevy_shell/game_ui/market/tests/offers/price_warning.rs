use super::*;

#[test]
fn market_create_warns_in_red_for_piece_prices_outside_the_average_range() -> TestResult {
    let (mut app, mut commands, outbox, root) = setup()?;
    let warning = |app: &mut App| {
        app.world_mut()
            .query::<(&Text, &TextColor)>()
            .iter(app.world())
            .find_map(|(text, color)| {
                (text.0 == "Piece price is far from the market average.").then_some(color.0)
            })
    };
    let red = Color::srgb(1., 0.3, 0.3);
    let item = button(&mut app, root, Kind::Item(0))?;
    app.world_mut().trigger(Activate { entity: item });
    let book = feature(&mut commands)?;
    edit(&mut app, "market.create.price", "126")?;
    assert_eq!(warning(&mut app), None, "book statistics are pending");

    let average = 100;
    outbox.bevy_market_reply(
        &book,
        &result(&wire::Reply::Book {
            definition: 42,
            page: 0,
            rows: vec![],
            statistics: wire::Statistics {
                definition: 42,
                as_of_us: 2592000000000,
                trades: 1,
                units: 1,
                minimum: Some(average),
                maximum: Some(average),
                average: Some(average),
                sell: wire::PriceSummary {
                    trades: 1,
                    units: 1,
                    minimum: Some(average),
                    maximum: Some(average),
                    average: Some(average),
                },
                ..default()
            },
            has_next: false,
        })?,
    );
    app.update();

    // soc-008 calls for strict bounds at 75% and 125% on the entered piece price.
    for side in ["market.create.sell", "market.create.buy"] {
        click(&mut app, side)?;
        edit(&mut app, "market.create.amount", "10")?;
        for (price, expected) in [
            ("74", Some(red)),
            ("75", None),
            ("100", None),
            ("125", None),
            ("126", Some(red)),
            ("", None),
            ("0", None),
            ("bad", None),
        ] {
            edit(&mut app, "market.create.price", price)?;
            assert_eq!(warning(&mut app), expected, "{side}, piece price {price:?}");
        }
    }
    edit(&mut app, "market.create.amount", "")?;
    edit(&mut app, "market.create.price", "126")?;
    assert_eq!(warning(&mut app), Some(red), "piece price alone warns");
    edit(&mut app, "market.create.amount", "10")?;
    click(&mut app, "market.create.confirm")?;
    let request = command(&mut commands)?;
    assert_eq!(
        (request.action, request.amount, request.price),
        (5, 10, 126)
    );
    Ok(())
}
