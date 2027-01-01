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
