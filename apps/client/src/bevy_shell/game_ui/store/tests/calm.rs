//! The Store stays as it is while its shown page is read again.
use super::*;

fn button(app: &mut App, kind: Kind) -> Result<(Entity, bool), Box<dyn std::error::Error>> {
    app.world_mut()
        .query::<(Entity, &Action, Has<InteractionDisabled>)>()
        .iter(app.world())
        .find_map(|(entity, action, stopped)| (action.kind == kind).then_some((entity, stopped)))
        .ok_or_else(|| format!("missing {kind:?}").into())
}

#[test]
fn a_reread_page_keeps_the_store_and_an_equal_one_its_buttons() -> ResultTest {
    let (mut app, mut rx, outbox) = fixture(250)?;
    let root = app.world().resource::<State>().root.ok_or("window")?;
    let buy = button(&mut app, Kind::Buy)?;
    assert!(!buy.1);
    for total in [250, 150] {
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .store_reload_page();
        assert_eq!(command(&mut rx)?.command_type, browse::COMMAND_TYPE);
        app.update();
        // The question stops the button where it is.
        assert_eq!(button(&mut app, Kind::Buy)?, (buy.0, true));
        assert!(!button(&mut app, Kind::Close)?.1);
        reply(
            &outbox,
            page(total).encode().map_err(|error| format!("{error:?}"))?,
            CommandStatus::Accepted,
        );
        app.update();
        assert_eq!(button(&mut app, Kind::Buy)? == buy, total == 250);
    }
    assert!(text(&mut app).contains("Coin balance: 150"));
    assert_eq!(app.world().resource::<State>().root, Some(root));
    Ok(())
}

/// Answers the purchase history with one purchase at this price.
fn history(outbox: &Outbox, price: u64) -> ResultTest {
    use oteryn_client_runtime::discovery::store::{
        StoreHistoryEntry, StoreHistoryPage, encode_history_page,
    };
    outbox.bevy_purchase_history_reply(&ServerMechanicResponse {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: encode_history_page(&StoreHistoryPage {
            total_pages: None,
            entries: vec![StoreHistoryEntry {
                order_id: [1, 1, 1, 1, 1, 1, 0x70, 1, 0x80, 1, 1, 1, 1, 1, 1, 1],
                offer_key: "store:test".into(),
                catalog_revision: "1".into(),
                price,
                currency: "TIBIA_COIN".into(),
                purchased_at_unix_ms: 1234,
            }],
            next_page_cursor: String::new(),
        })
        .map_err(|error| format!("{error:?}"))?,
    });
    Ok(())
}

fn words(app: &mut App) -> Result<(Entity, String), Box<dyn std::error::Error>> {
    app.world_mut()
        .query::<(Entity, &Field, &EditableText)>()
        .iter(app.world())
        .find_map(|(entity, field, text)| {
            (field.0 == WORDS).then(|| (entity, text.value().to_string()))
        })
        .ok_or_else(|| "missing field".into())
}

#[test]
fn an_equal_history_answer_keeps_the_buttons_and_a_new_one_the_typed_words() -> ResultTest {
    let (mut app, mut rx, outbox) = fixture(250)?;
    click(&mut app, Kind::History(false))?;
    assert_eq!(command(&mut rx)?.command_type, 501);
    history(&outbox, 100)?;
    app.update();
    assert!(text(&mut app).contains("-100"));
    let apply = button(&mut app, Kind::Filter)?;
    assert!(!apply.1);
    write(&mut app, WORDS, "pro");
    let typed = words(&mut app)?;
    assert_eq!(typed.1, "pro");
    for price in [100, 200] {
        click(&mut app, Kind::History(false))?;
        assert_eq!(command(&mut rx)?.command_type, 501);
        app.update();
        // The question stops the button where it is.
        assert_eq!(button(&mut app, Kind::Filter)?, (apply.0, true));
        assert!(!button(&mut app, Kind::Close)?.1);
        history(&outbox, price)?;
        app.update();
        assert_eq!(button(&mut app, Kind::Filter)? == apply, price == 100);
        assert_eq!(words(&mut app)?, typed);
    }
    let shown = text(&mut app);
    assert!(shown.contains("-200") && !shown.contains("-100"), "{shown}");
    Ok(())
}
