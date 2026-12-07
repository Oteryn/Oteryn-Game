use super::*;

#[test]
fn market_catalogue_applies_exact_tier_independently_of_class() -> TestResult {
    let (mut app, mut commands, outbox, _) = setup()?;
    outbox.market_catalogue_presentation_initialize(true);
    app.update();
    edit(&mut app, "market.filter.tier", "1")?;
    click(&mut app, "market.filter.apply")?;
    let command = feature(&mut commands)?;
    assert_eq!(command.capability, 63);
    assert_eq!(command.kind, 6126);
    assert_eq!(
        wire::decode_query(&command.payload).map_err(|e| format!("{e:?}"))?,
        wire::Query::Catalogue {
            filter: Filter {
                forge_tier: Some(1),
                ..Filter::default()
            },
            page: 0,
        }
    );
    outbox.bevy_market_reply(
        &command,
        &result(&wire::Reply::Catalogue {
            items: vec![],
            categories: vec!["Swords".into()],
            page: 0,
            has_next: false,
        })?,
    );
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "No items match these catalogue filters")
    );
    Ok(())
}

#[test]
fn market_catalogue_tier_displays_specific_refusals() -> TestResult {
    let (mut app, mut commands, outbox, _) = setup()?;
    outbox.market_catalogue_presentation_initialize(true);
    app.update();
    edit(&mut app, "market.filter.tier", "256")?;
    click(&mut app, "market.filter.apply")?;
    assert!(commands.try_recv().is_err());
    app.update();
    assert_market_text(
        &mut app,
        "Enter a forge tier from 0 to 255 or leave it blank.",
    );
    edit(&mut app, "market.filter.tier", "0")?;
    edit(&mut app, "market.filter.forge", "3")?;
    for (code, text) in [
        (2, "Market refused: insufficient funds"),
        (3, "Market refused: insufficient items"),
        (4, "Market refused: inbox full"),
        (5, "Market refused: offer limit reached"),
        (6, "Market refused: offer is no longer available"),
        (7, "Market refused: this is your offer"),
        (8, "Market refused: touched-item limit reached"),
        (
            9,
            "Tier-filtered catalogue unavailable. Close any active trade and try again.",
        ),
        (10, "Market refused: balance limit reached"),
        (11, "Market refused: no depot locker"),
        (12, "Market refused: Premium required"),
        (13, "Market refused: junior account"),
        (14, "Market refused: item is not marketable"),
        (15, "Market refused: order book busy"),
    ] {
        click(&mut app, "market.filter.apply")?;
        let command = feature(&mut commands)?;
        assert_eq!(
            wire::decode_query(&command.payload).map_err(|e| format!("{e:?}"))?,
            wire::Query::Catalogue {
                filter: Filter {
                    forge_tier: Some(0),
                    forge_class: Some(3),
                    ..Filter::default()
                },
                page: 0,
            }
        );
        outbox.bevy_market_reply(&command, &result(&wire::Reply::Refused { code })?);
        app.update();
        assert_market_text(&mut app, text);
    }
    edit(&mut app, "market.filter.tier", "")?;
    click(&mut app, "market.filter.apply")?;
    let command = feature(&mut commands)?;
    assert_eq!(
        wire::decode_query(&command.payload).map_err(|e| format!("{e:?}"))?,
        wire::Query::Catalogue {
            filter: Filter {
                forge_class: Some(3),
                ..Filter::default()
            },
            page: 0,
        }
    );
    Ok(())
}

fn assert_market_text(app: &mut App, expected: &str) {
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == expected),
        "missing Market text: {expected}"
    );
}
