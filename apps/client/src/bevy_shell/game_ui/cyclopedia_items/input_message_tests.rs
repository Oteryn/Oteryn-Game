//! Refused search and price input must say why; the level filter rereads the level.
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

#[test]
fn level_filter_rereads_the_level_each_time_it_is_turned_on() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::{GeneralStats, TabExtension, TabView};
    let (mut app, _link, mut receiver, outbox) = catalogue_window()?;
    outbox.bevy_cyclopedia_initialize(true, true, true);
    let asked = |receiver: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>| {
        std::iter::from_fn(|| receiver.try_recv().ok())
            .any(|sent| matches!(sent, PlayCommand::Feature(c) if c.capability == 199))
    };
    click(&mut app, Action::Level)?;
    assert!(asked(&mut receiver), "first use asks for the level");
    outbox.bevy_cyclopedia_result(&oteryn_client_runtime::raw_feature::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_client_runtime::raw_feature::CommandStatus::Accepted,
        payload: TabView::GeneralStats(GeneralStats {
            level: 40,
            ..Default::default()
        })
        .encode_extended(&TabExtension {
            vocation_id: Some(6),
            deaths: None,
        })
        .map_err(|_| "stats")?,
    });
    app.update();
    click(&mut app, Action::Level)?;
    // The next frame rebuilds the window; a later click uses the new controls.
    app.update();
    while receiver.try_recv().is_ok() {}
    click(&mut app, Action::Level)?;
    assert!(asked(&mut receiver), "a later level-up is never reread");
    Ok(())
}
