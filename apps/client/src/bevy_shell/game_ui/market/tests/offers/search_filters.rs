use super::*;

/// The hand buttons belong to the weapon categories, so a search of every category drops them.
/// Otherwise the found wares stay hidden behind a filter whose buttons are disabled.
#[test]
fn a_search_drops_the_hand_filter() -> TestResult {
    let (mut app, _commands, _outbox, _) = setup()?;
    let owner = app.world().non_send::<HostOwner>();
    (owner.play.as_ref().ok_or("play")?.link).bevy_item_details_selected(true);
    click(&mut app, "market.filter.two_handed")?;
    app.update();
    let hands = |app: &App| -> Result<bool, &'static str> {
        let owner = app.world().non_send::<HostOwner>();
        let play = owner.play.as_ref().ok_or("play")?;
        Ok(play.link.market_panel().hand_filter.is_some())
    };
    assert!(hands(&app)?);
    let source = find(&mut app, "market.search")?;
    app.world_mut().trigger(bevy::ui_widgets::ValueChange {
        source,
        value: String::from("potion"),
        is_final: false,
    });
    assert!(!hands(&app)?);
    Ok(())
}
