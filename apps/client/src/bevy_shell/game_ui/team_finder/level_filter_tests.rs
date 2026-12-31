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
