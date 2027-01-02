//! A level filter that is not a number must say so.
use super::*;

#[test]
fn invalid_level_search_explains_itself() -> Result {
    let (mut app, mut rx, _outbox) = fixture(true)?;
    while rx.try_recv().is_ok() {}
    level(&mut app, "abc");
    click(&mut app, Kind::Filter(TeamFilter::default()))?;
    app.update();
    app.update();
    assert!(rx.try_recv().is_err(), "an invalid level was searched");
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0.contains("Enter a level as a whole number")),
        "no explanation shown"
    );
    // A level that can be searched takes the explanation away.
    level(&mut app, "20");
    click(&mut app, Kind::Filter(TeamFilter::default()))?;
    app.update();
    app.update();
    assert!(
        !app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0.contains("Enter a level as a whole number")),
        "the old explanation stands beside the new rows"
    );
    Ok(())
}

fn level(app: &mut App, value: &str) {
    for (field, mut text) in app
        .world_mut()
        .query::<(&Field, &mut EditableText)>()
        .iter_mut(app.world_mut())
    {
        if matches!(field, Field::Level) {
            *text = EditableText::new(value);
        }
    }
}

#[test]
fn publishing_keeps_the_row_of_the_answer_in_the_listing_form() -> Result {
    let (mut app, _commands, _outbox) = manage_team(Some(advertised(10)))?;
    listing_texts(&mut app, ["40", "90", "15", "5", "2", "1", "2", "7", "12"]);
    let reserved = |app: &mut App, wanted: &str| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Text, &Node)>()
            .iter(world)
            .filter(|(_, text, node)| text.0 == wanted && node.min_height == px(14.))
            .map(|(entity, _, node)| (entity, node.display))
            .collect::<Vec<_>>()
    };
    // The page has one such row for the listing and one for the members.
    let before = reserved(&mut app, "");
    click(&mut app, Kind::Publish(Vec::new()))?;
    app.update();
    let waiting = reserved(&mut app, tr!("Waiting for the server"));
    let [(row, Display::Flex)] = waiting[..] else {
        return Err(format!("one shown answer: {waiting:?}").into());
    };
    assert!(before.contains(&(row, Display::Flex)));
    Ok(())
}
