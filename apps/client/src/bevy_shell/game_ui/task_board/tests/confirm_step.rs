//! Delivery asks first; the fight list cannot be paged while a page is loading.
use super::*;
use crate::combat_input::PlayCommand;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn texts(app: &mut App) -> Vec<String> {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect()
}

fn click_caption(app: &mut App, label: &str) -> TestResult {
    let entity = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == label).then_some(parent.parent()))
        .ok_or("caption")?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}

#[test]
fn weekly_delivery_is_sent_only_after_confirmation() -> TestResult {
    let mut value = panel();
    value
        .weekly
        .as_mut()
        .ok_or("board")?
        .weekly
        .deliveries
        .push(DeliveryTask {
            item: 123,
            required: 2,
            current: 2,
            delivered: false,
        });
    let (mut app, mut commands, _outbox) = extra_fixture(value)?;
    extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Weekly)))?;
    while commands.try_recv().is_ok() {}
    extra_click(&mut app, |kind| matches!(kind, Kind::Deliver(0)))?;
    assert!(
        commands.try_recv().is_err(),
        "one click delivered the items"
    );
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text == "Do you really want to deliver 2x item 123?")
    );
    click_caption(&mut app, "Confirm")?;
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("delivery command".into());
    };
    assert!(!command.payload.is_empty());
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn next_fights_waits_for_the_page_in_flight() -> TestResult {
    use model::task_board::soulpit as wire;
    let mut value = panel();
    value.fights.reply = Some(wire::Reply {
        status: wire::Status::Catalogue,
        balance: Some(37),
        authorization: None,
        next: Some(5),
        total: 9,
        rules: wire::EntryRules {
            required_level: 8,
            time_limit_seconds: 600,
            authorization_ms: 10000,
        },
        entries: vec![],
        reason: String::new(),
    });
    value.fights.received_at = Some(std::time::Instant::now());
    value.fights.pending = Some(wire::Request::Catalogue { after: 5 });
    let (mut app, _commands, _outbox) = extra_fixture(value)?;
    extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Soulseals)))?;
    assert!(
        !app.world_mut()
            .query::<&Action>()
            .iter(app.world())
            .any(|action| matches!(action.kind, Kind::Extra(extras::Action::Page(_)))),
        "Next fights can be pressed while a page is loading"
    );
    Ok(())
}
