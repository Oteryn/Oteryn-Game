//! Refused search and price input must say why.
use super::*;

fn type_into<C: Component>(app: &mut App, value: &str) -> TestResult {
    app.world_mut()
        .query_filtered::<&mut EditableText, With<C>>()
        .single_mut(app.world_mut())?
        .editor_mut()
        .set_text(value);
    Ok(())
}

#[test]
fn over_long_search_explains_itself() -> TestResult {
    let (mut app, _link, _receiver, _outbox) = catalogue_window()?;
    type_into::<Search>(&mut app, &format!("{}x", "é".repeat(128)))?;
    click(&mut app, Action::Browse)?;
    app.update();
    assert!(visible(&mut app).contains("Search text is too long"));
    type_into::<Search>(&mut app, "")?;
    click(&mut app, Action::Browse)?;
    app.update();
    assert!(!visible(&mut app).contains("Search text is too long"));
    Ok(())
}

#[test]
fn price_that_is_not_a_number_explains_itself() -> TestResult {
    let (mut app, link, _receiver, outbox) = catalogue_window()?;
    outbox.bevy_analyser_initialize();
    click(&mut app, Action::Select(42))?;
    app.update();
    type_into::<OwnPrice>(&mut app, "10k")?;
    click(&mut app, Action::OwnValue)?;
    app.update();
    assert!(!link.analyser_panel().loot_prices.contains_key(&42));
    assert!(visible(&mut app).contains("Enter a price as a whole number"));
    Ok(())
}
