//! The description box and the result of the forge say what Tibia says: what a click costs, what
//! a failure takes, and what is still missing.
use super::*;

/// Every text the description box can show on this page.
fn told(app: &mut App, part: &str) -> bool {
    app.world_mut()
        .query::<&Hint>()
        .iter(app.world())
        .any(|hint| hint.0.contains(part))
}
fn named(app: &mut App, name: &str) -> bool {
    app.world_mut()
        .query::<&Name>()
        .iter(app.world())
        .any(|found| found.as_str() == name)
}

#[test]
fn the_cores_tell_the_chances_of_an_event_and_their_price() -> Result<(), Error> {
    let mut p = panel()?;
    p.open = true;
    // The server answered 65% without a core: an event is on.
    let (mut app, _commands, _outbox) = fixture(p.clone())?;
    assert!(reads(&mut app, "65%") && reads(&mut app, "Improve to 80%"));
    for text in [
        "from 65% to 80% at the cost of one exalted core.",
        "get a 50% chance of keeping the tier of the second item",
        "Be warned! If the fusion fails, the item loses one tier.",
    ] {
        assert!(told(&mut app, text), "{text}");
    }

    p.boost = true;
    p.protect = true;
    p.preview.quote.as_mut().ok_or("quote")?.selection = p.selection().ok_or("selection")?;
    let (mut app, _commands, _outbox) = fixture(p)?;
    assert!(reads(&mut app, "65%") && reads(&mut app, "Improve to 65%"));
    for text in [
        "This will reduce your chance from 65% to 50%.",
        "Note that you will lose the chance to keep the tier on the second item",
    ] {
        assert!(told(&mut app, text), "{text}");
    }
    Ok(())
}

#[test]
fn the_large_button_says_what_is_missing() -> Result<(), Error> {
    const CHOOSE: &str = "Please select all required ingredients.";
    const LACKING: &str = "You do not have all the ingredients you need.";
    const READY: &str = "This will consume or alter the required ingredients.";
    let ready = panel()?;
    let mut poor = ready.clone();
    poor.preview
        .quote
        .as_mut()
        .ok_or("quote")?
        .resources
        .carried_gold = 0;
    let mut empty = ready.clone();
    (empty.first_item, empty.second_item) = (0, 0);
    for (p, wanted) in [(ready, READY), (poor, LACKING), (empty, CHOOSE)] {
        let (mut app, _commands, _outbox) = fixture(Panel { open: true, ..p })?;
        for text in [CHOOSE, LACKING, READY] {
            assert_eq!(told(&mut app, text), text == wanted, "{text}");
        }
    }
    Ok(())
}

#[test]
fn a_transfer_without_a_choice_says_what_to_do() -> Result<(), Error> {
    let mut p = panel()?;
    p.open = true;
    p.operation = Operation::Transfer;
    (p.first_item, p.second_item) = (0, 0);
    p.preview.quote = None;
    p.preview.items = vec![item(3, 2)?];
    p.preview.page = Some(wire::Page {
        after: 0,
        next: None,
        items: p.preview.items.clone(),
        resources: wire::Resources::default(),
    });
    let (mut app, _commands, _outbox) = fixture(p.clone())?;
    assert!(told(&mut app, "Please select an item above to continue."));
    assert!(!told(&mut app, "???"));
    // An imbued item is not in the list of the server.
    p.preview.items.clear();
    if let Some(page) = &mut p.preview.page {
        page.items.clear();
    }
    let (mut app, _commands, _outbox) = fixture(p)?;
    assert!(has_text(
        &mut app,
        "Note that imbued items cannot be used for a transfer."
    ));
    Ok(())
}

#[test]
fn the_listed_items_carry_their_worth_for_the_loot_frames() -> Result<(), Error> {
    use crate::bevy_shell::game_ui::projection::ItemWorth;
    let mut p = panel()?;
    p.open = true;
    let (mut app, _commands, _outbox) = fixture(p)?;
    let worth: Vec<u32> = app
        .world_mut()
        .query::<&ItemWorth>()
        .iter(app.world())
        .map(|worth| worth.0)
        .collect();
    assert!(worth.contains(&2) && worth.contains(&3), "{worth:?}");
    Ok(())
}

#[test]
fn the_outcome_lights_the_item_for_a_moment() -> Result<(), Error> {
    use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};
    for (good, light) in [
        (true, "forge.result.success"),
        (false, "forge.result.failure"),
    ] {
        let mut p = panel()?;
        p.open = true;
        let (mut app, _commands, outbox) = fixture(p)?;
        click(&mut app, Kind::Submit)?;
        let payload = serde_json::to_vec(&serde_json::json!({
            "operation": "fusion", "succeeded": good, "applied": true,
            "reason": null, "bonus": 0,
            "result": {
                "dust": 0, "dust_limit": 100, "first_tier": if good { 2 } else { 1 },
                "second_tier": null, "gold_spent": 100, "cores_spent": 2,
                "slivers_spent": 0, "slivers_created": 0, "cores_created": 0
            }
        }))?;
        outbox.bevy_forge_test_result(&ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload,
        });
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
        app.update();
        assert!(has_text(&mut app, "Fusion Result"));
        assert!(!named(&mut app, light));
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            4600,
        )));
        app.update();
        assert!(named(&mut app, light), "{light}");
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            1000,
        )));
        app.update();
        assert!(!named(&mut app, light), "{light} ends");
    }
    Ok(())
}
