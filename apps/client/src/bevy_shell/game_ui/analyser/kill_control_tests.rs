//! The Kill Tracker window can set goals and ask for hunting tasks itself.
use super::*;

#[test]
fn kill_tracker_window_sets_a_goal_and_refreshes_tasks() -> TestResult {
    let (mut app, outbox) = app()?;
    outbox.push(vec![SessionEvent::AnalyserFacts(AppliedDelta {
        server_sequence: 2,
        base_revision: 2,
        new_revision: 3,
        value: vec![AnalyserFact::KillLoot {
            race: std::num::NonZeroU32::new(5),
            corpse_items: vec![],
            gold: 0,
        }],
    })]);
    select(&mut app, Tool::Kills)?;
    for (field, value) in [(9, "5"), (10, "10")] {
        app.world_mut()
            .query::<(&ConfigField, &mut bevy::text::EditableText)>()
            .iter_mut(app.world_mut())
            .find_map(|(id, text)| (id.0 == field && id.1 == Tool::Kills).then_some(text))
            .ok_or("kill goal field")?
            .editor_mut()
            .set_text(value);
    }
    click_caption(&mut app, "Set kill goal")?;
    app.update();
    let text = report(&mut app)?;
    assert!(text.contains("Race #5: 1 / 10"), "{text}");
    click_caption(&mut app, "Refresh hunting tasks")?;
    app.update();
    let text = report(&mut app)?;
    assert!(text.contains("Hunting tasks unavailable"), "{text}");
    Ok(())
}
