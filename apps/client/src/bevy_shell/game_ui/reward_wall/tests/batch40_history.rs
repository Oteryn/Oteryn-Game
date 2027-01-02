//! The collected rewards are a table with OTClient's three columns.
use super::*;
use oteryn_client_ui::localization::{Language, with_language};

fn receipt(reset_day: i64, streak: u32, own_character: bool) -> daily_reward::details::Receipt {
    daily_reward::details::Receipt {
        epoch: 42,
        reset_day,
        lane_day: 1,
        streak,
        jokers_spent: 1,
        own_character,
    }
}

/// The texts of each line of the table, from top to bottom.
fn lines(app: &mut App) -> Vec<Vec<String>> {
    let world = app.world_mut();
    let table = world
        .query::<(&Name, &Children)>()
        .iter(world)
        .find_map(|(name, lines)| (name.as_str() == "reward_wall.history").then_some(lines));
    let children = |entity: Entity| {
        world
            .get::<Children>(entity)
            .map(|children| children.iter().collect::<Vec<_>>())
            .unwrap_or_default()
    };
    let text = |entity: Entity| world.get::<Text>(entity).map(|text| text.0.clone());
    table
        .into_iter()
        .flat_map(|lines| lines.iter())
        .map(|line| {
            children(line)
                .into_iter()
                .flat_map(children)
                .filter_map(text)
                .collect()
        })
        .collect()
}

fn history(rows: &[daily_reward::details::Receipt]) -> Result<App, Box<dyn std::error::Error>> {
    let (mut app, _, outbox) = fixture()?;
    let mut panel = panel();
    let details = panel.details.as_mut().ok_or("details")?;
    details.history.fill(None);
    for (place, row) in details.history.iter_mut().zip(rows) {
        *place = Some(*row);
    }
    outbox.bevy_reward_wall(panel);
    app.update();
    click(&mut app, Kind::History)?;
    Ok(app)
}

#[test]
fn the_history_shows_date_streak_and_event_in_columns() -> TestResult {
    let mut app = history(&[receipt(1, 9, false), receipt(0, 8, true)])?;
    assert_eq!(
        lines(&mut app),
        [
            ["Date", "Streak", "Event"],
            [
                "1970-01-02",
                "9",
                "Day 1, jokers spent: 1, another account character"
            ],
            ["1970-01-01", "8", "Day 1, jokers spent: 1, this character"],
        ]
    );
    Ok(())
}

#[test]
fn a_polish_player_reads_the_history_in_polish() -> TestResult {
    with_language(Language::Pl, || -> TestResult {
        let mut app = history(&[receipt(0, 9, false)])?;
        assert_eq!(
            lines(&mut app),
            [
                ["Data", "Seria", "Zdarzenie"],
                [
                    "1970-01-01",
                    "9",
                    "Dzień 1, zużyte jokery: 1, inna postać na koncie"
                ],
            ]
        );
        let mut app = history(&[])?;
        assert!(texts(&mut app).contains("Nie odebrano jeszcze żadnej nagrody"));
        Ok(())
    })
}
