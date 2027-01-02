//! The order of the achievements that the player picks above the list.
use super::*;
use oteryn_client_runtime::{
    account_achievements::{AccountAchievementRow, AccountAchievementsResult},
    cyclopedia_character::achievements::AchievementPage,
};
use oteryn_client_ui::account_achievements::AchievementSort;

/// The names of the listed achievements, from the top.
fn listed(app: &mut App) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let page = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, name)| (name.as_str() == "cyclopedia.page").then_some(entity))
        .ok_or("the page")?;
    let mut names = Vec::new();
    let mut open = vec![page];
    while let Some(entity) = open.pop() {
        if app
            .world()
            .get::<crate::bevy_shell::text_outline::Outline>(entity)
            .is_some()
        {
            continue;
        }
        if let Some(text) = app.world().get::<Text>(entity)
            && app
                .world()
                .get::<Name>(entity)
                .is_some_and(|name| name.as_str() == "cyclopedia.achievement.name")
        {
            names.push(text.0.clone());
        }
        if let Some(children) = app.world().get::<Children>(entity) {
            open.extend(children.iter().rev());
        }
    }
    Ok(names)
}

#[test]
fn the_achievements_follow_the_order_the_player_picks() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    let tab = Kind::Tab(Tab::Character(CharacterTab::Achievements));
    click(&mut app, tab)?;
    let read = outbox
        .take_test_character_read(&mut commands)
        .ok_or("achievement read")?;
    // The server sends them by key.
    let rows = [
        ("a", "Wanderer", 2, 3_000),
        ("b", "Baker", 1, 1_000),
        ("c", "Miner", 3, 2_000),
    ]
    .map(|(key, name, grade, earned_at)| AccountAchievementRow {
        key: format!("oteryn:achievement/{key}"),
        name: name.into(),
        description: "Found in play".into(),
        grade,
        points: 1,
        earned_at,
        secret: false,
    });
    let page = AchievementPage {
        character: [7; 16],
        name: "Explorer".into(),
        page: AccountAchievementsResult {
            total_points: 3,
            fact_count: 3,
            page: 0,
            has_more: false,
            rows: rows.into(),
        },
    };
    let payload = page.encode().map_err(|_| "encode achievements")?;
    achievement_response(&outbox, read, payload)?;
    app.update();
    assert_eq!(listed(&mut app)?, ["Baker", "Miner", "Wanderer"]);
    for (sort, names) in [
        (AchievementSort::Grade, ["Miner", "Wanderer", "Baker"]),
        (AchievementSort::Earned, ["Wanderer", "Miner", "Baker"]),
        (AchievementSort::Name, ["Baker", "Miner", "Wanderer"]),
    ] {
        click(&mut app, Kind::AchievementSort(sort))?;
        app.update();
        assert_eq!(listed(&mut app)?, names, "{sort:?}");
    }
    assert!(commands.try_recv().is_err(), "sorting asks for nothing");
    Ok(())
}
