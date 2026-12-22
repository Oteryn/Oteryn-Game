use super::*;

fn ware(definition: u32, name: &str, depot_units: u64) -> Ware {
    Ware {
        definition,
        name: name.into(),
        categories: vec!["Swords".into()],
        vocations: None,
        level: Some(30),
        forge_class: None,
        depot_units,
        appearance: None,
    }
}
fn wares(items: Vec<Ware>, page: u32) -> wire::Reply {
    wire::Reply::Catalogue {
        items,
        categories: vec!["Swords".into()],
        page,
        has_next: false,
    }
}
fn empty_book(definition: u32) -> wire::Reply {
    wire::Reply::Book {
        definition,
        page: 0,
        rows: vec![],
        has_next: false,
        statistics: wire::Statistics {
            definition,
            as_of_us: 2592000000000,
            ..default()
        },
    }
}
fn create_offer(
    app: &mut App,
    commands: &mut CommandsReceiver,
    side: &str,
    amount: &str,
) -> Result<(u8, u32, u32, u64), Box<dyn std::error::Error>> {
    edit(app, "market.create.amount", amount)?;
    edit(app, "market.create.price", "100")?;
    click(app, side)?;
    click(app, "market.create.confirm")?;
    let sent = command(commands)?;
    Ok((sent.action, sent.definition, sent.amount, sent.price))
}

/// The open item owns the offer: paging or filtering the list neither blocks nor retargets it.
#[test]
fn market_offer_keeps_the_open_item_when_the_catalogue_moves_on() -> TestResult {
    for filtered in [false, true] {
        for (side, action) in [("market.create.sell", 6), ("market.create.buy", 5)] {
            let (mut app, mut commands, outbox, root) = setup()?;
            let item = button(&mut app, root, Kind::Item(0))?;
            app.world_mut().trigger(Activate { entity: item });
            let book = feature(&mut commands)?;
            outbox.bevy_market_reply(&book, &result(&empty_book(42))?);
            app.update();
            let page = if filtered {
                let link = &app
                    .world()
                    .non_send::<HostOwner>()
                    .play
                    .as_ref()
                    .ok_or("play")?
                    .link;
                assert!(link.market_query(MarketQuery::Catalogue {
                    filter: Filter {
                        search: "second".into(),
                        ..default()
                    },
                    page: 0,
                }));
                0
            } else {
                let next = button(&mut app, root, Kind::Catalogue(1))?;
                app.world_mut().trigger(Activate { entity: next });
                1
            };
            let query = feature(&mut commands)?;
            outbox.bevy_market_reply(
                &query,
                &result(&wares(vec![ware(43, "Second blade", 9)], page))?,
            );
            app.update();
            let context = format!("{side}, filtered {filtered}");
            assert_eq!(
                create_offer(&mut app, &mut commands, side, "2")
                    .map_err(|error| format!("{context}: {error}"))?,
                (action, 42, 2, 100),
                "{context}"
            );
        }
    }
    Ok(())
}

/// An item opened from a shortcut has no catalogue row; Sell loads its depot stock first.
#[test]
fn market_offer_for_an_item_outside_the_catalogue_loads_its_stock_to_sell() -> TestResult {
    for (stock, expected) in [(3, Some((6, 42, 3, 100))), (0, None)] {
        let (mut app, mut commands, outbox, _) =
            setup_with_catalogue(&wares(vec![ware(43, "Second blade", 9)], 0))?;
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        assert!(link.market_query(MarketQuery::Book {
            definition: 42,
            page: 0
        }));
        let book = feature(&mut commands)?;
        outbox.bevy_market_reply(&book, &result(&empty_book(42))?);
        app.update();
        assert!(
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0 == "Create offer: Item 42"),
            "the form must name the open item"
        );
        assert!(commands.try_recv().is_err());

        click(&mut app, "market.create.sell")?;
        app.update();
        let lookup = feature(&mut commands)?;
        assert_eq!(
            wire::decode_query(&lookup.payload).map_err(|e| format!("{e:?}"))?,
            MarketQuery::Catalogue {
                filter: Filter {
                    depot_only: true,
                    ..default()
                },
                page: 0
            }
        );
        let owned = if stock == 0 {
            vec![]
        } else {
            vec![ware(42, "Test blade", stock)]
        };
        outbox.bevy_market_reply(&lookup, &result(&wares(owned, 0))?);
        app.update();
        app.update();
        let sent = create_offer(&mut app, &mut commands, "market.create.sell", "3").ok();
        assert_eq!(sent, expected, "{stock} in the depot");
        if stock == 0 {
            assert!(
                app.world_mut()
                    .query::<&Text>()
                    .iter(app.world())
                    .any(|text| text.0.contains("You do not have that many of this item"))
            );
            assert_eq!(
                create_offer(&mut app, &mut commands, "market.create.buy", "3")?,
                (5, 42, 3, 100)
            );
        }
    }
    Ok(())
}

/// The stock hint names the side button, so both use the player's language.
#[test]
fn market_offer_sides_are_translated() -> TestResult {
    use oteryn_client_ui::localization::{Language, with_language};
    with_language(Language::Pl, || {
        let (mut app, _commands, _outbox, _) = setup()?;
        for (name, caption) in [
            ("market.create.buy", "Kup"),
            ("market.create.sell", "Sprzedaj"),
        ] {
            let side = app
                .world_mut()
                .query::<(Entity, &Name)>()
                .iter(app.world())
                .find_map(|(entity, found)| (found.as_str() == name).then_some(entity))
                .ok_or(name)?;
            assert!(
                app.world_mut()
                    .query::<(&Text, &ChildOf)>()
                    .iter(app.world())
                    .any(|(text, parent)| parent.parent() == side && text.0 == caption),
                "{caption}"
            );
        }
        Ok(())
    })
}
