//! What the statistics page tells when the pointer rests on it.
use super::*;
use crate::bevy_shell::game_ui::parts::{HoverText, Progress};

#[test]
fn the_statistics_explain_bonuses_bars_and_empty_stamina() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    outbox.bevy_hud_skills_fixture()?;
    // The answer holds a character without stamina.
    general_response(&outbox)?;
    app.update();
    let world = app.world_mut();
    let hints: Vec<_> = world
        .query::<&HoverText>()
        .iter(world)
        .map(|hint| hint.0.clone())
        .collect();
    for text in [
        // Skills of level 23 raised to 24, 45% on their way; the level is 23.45% on its way.
        "23 +1",
        "You have 55 percent to go",
        "You have 77 percent to go",
        "You have 0 hours and 00 minutes left\n\
         You do not receive experience or loot from monsters",
    ] {
        assert!(hints.iter().any(|hint| hint == text), "{text}: {hints:?}");
    }
    let fill = world
        .query_filtered::<(&Children, &HoverText), With<Progress>>()
        .iter(world)
        .find_map(|(parts, hint)| {
            (hint.0.contains("0 hours").then(|| parts.first().copied())).flatten()
        })
        .ok_or("the stamina bar")?;
    let ink = world.get::<BackgroundColor>(fill).ok_or("its colour")?;
    assert_eq!(ink.0, Color::BLACK);
    Ok(())
}
