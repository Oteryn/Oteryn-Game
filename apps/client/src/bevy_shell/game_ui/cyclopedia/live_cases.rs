//! What moves on while a page of the character stays open.
use super::*;
use crate::bevy_shell::game_ui::parts::HoverText;
use oteryn_client_runtime::{
    cyclopedia_character::combat::{CombatStat, CombatStats},
    potion_durations::PotionDuration,
};

fn potion(item_id: u32, remaining_ms: u64) -> PotionDuration {
    PotionDuration {
        source: 1,
        item_id,
        percent: 0,
        remaining_ms,
    }
}

#[test]
fn a_potion_drunk_beside_the_open_page_appears_with_its_time() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(&mut app, Kind::Tab(Tab::Character(CharacterTab::Misc)))?;
    command(&outbox, &mut commands)?;
    let mut stats = CombatStats::new(CharacterTab::Misc, 1, 1, 1).map_err(|_| "stats")?;
    stats
        .set(CombatStat::Momentum, 25_000)
        .map_err(|_| "momentum")?;
    response(
        &outbox,
        TabView::Combat(stats).encode().map_err(|_| "encode")?,
    );
    app.update();
    let shown = texts(&mut app);
    assert!(
        shown.iter().any(|row| row == "Momentum: + 2.5%"),
        "{shown:?}"
    );
    assert!(!shown.iter().any(|row| row == "Active Concoctions"));

    outbox.bevy_potion_durations(vec![potion(36_724, 3_600_000), potion(0, 900_000)]);
    app.update();
    let shown = texts(&mut app);
    assert!(shown.iter().any(|row| row == "Active Concoctions"));
    assert!(shown.iter().any(|row| row == "60:00"), "{shown:?}");
    let world = app.world_mut();
    let named = world
        .query::<&HoverText>()
        .iter(world)
        .filter(|hint| hint.0 == "Strike Enhancement")
        .count();
    assert_eq!(named, 1);

    // The effect ends, and its picture goes.
    outbox.bevy_potion_durations(vec![potion(36_724, 1)]);
    std::thread::sleep(std::time::Duration::from_millis(5));
    app.update();
    assert!(
        !texts(&mut app)
            .iter()
            .any(|row| row == "Active Concoctions")
    );
    Ok(())
}

#[test]
fn the_statistics_follow_the_character_without_a_refresh() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    general_response(&outbox)?;
    app.update();
    let level = |app: &mut App| {
        texts(app)
            .into_iter()
            .find(|row| row.starts_with("Level: "))
    };
    let before = level(&mut app).ok_or("the level")?;
    // The Skills window hears of another level.
    outbox.bevy_hud_skills_fixture()?;
    app.update();
    let after = level(&mut app).ok_or("the level")?;
    assert_ne!(before, after);
    Ok(())
}
