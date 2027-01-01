//! The reward wall with and without the player's own pictures.
use super::*;
use crate::bevy_shell::{
    game_ui::parts::probe::{cells, install as install_art},
    local_art::{Art, tests::write},
};

const CHECK: Art = Art::new("images/dailyreward/icon-checkmark.png", 26, 13);
const LOCK: Art = Art::new("images/icon-lock-red.png", 11, 12);
const BRONZE: Art = Art::new("images/dailyreward/icon-rewardstreak-bronze.png", 66, 44);
const PLAIN: Art = Art::new("images/dailyreward/icon-rewardstreak-default.png", 66, 44);
const ALL: [Art; 4] = [CHECK, LOCK, BRONZE, PLAIN];

/// The third day waits to be collected after this streak.
fn wall(
    folder: &std::path::Path,
    streak: u32,
    claimed: bool,
) -> Result<App, Box<dyn std::error::Error>> {
    let (mut app, _commands, outbox) = fixture()?;
    let mut shown = panel();
    if let Some(wall) = &mut shown.wall {
        wall.lane_day = 3;
        wall.streak = streak;
        wall.claimed = claimed;
    }
    install_art(&mut app, folder);
    outbox.bevy_reward_wall(shown);
    app.update();
    Ok(app)
}

#[test]
fn days_and_streak_show_the_pictures_of_their_state() -> TestResult {
    let folder = tempfile::tempdir()?;
    for art in ALL {
        write(folder.path(), art)?;
    }
    for (streak, claimed, counts) in [(24, false, [2, 4, 0, 1]), (25, true, [3, 4, 1, 0])] {
        let mut app = wall(folder.path(), streak, claimed)?;
        assert_eq!(ALL.map(|art| cells(&mut app, art).len()), counts);
    }
    Ok(())
}

#[test]
fn without_the_folder_the_days_keep_their_names_only() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut app = wall(folder.path(), 25, true)?;
    assert_eq!(ALL.map(|art| cells(&mut app, art).len()), [0; 4]);
    assert!(texts(&mut app).contains("Day 3"));
    Ok(())
}

/// The scroll behind an amount is as light as the amount itself.
#[test]
fn an_amount_stands_on_a_dark_strip() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut app = wall(folder.path(), 1, false)?;
    let world = app.world_mut();
    let strips: Vec<Color> = world
        .query::<(&Text, &ChildOf)>()
        .iter(world)
        .filter(|(text, _)| text.0 == "3 / 0")
        .filter_map(|(_, strip)| Some(world.get::<BackgroundColor>(strip.parent())?.0))
        .collect();
    assert!(!strips.is_empty(), "no amount");
    for colour in strips {
        let dark = colour.to_srgba();
        assert!(dark.alpha > 0.5 && dark.red < 0.1, "{dark:?}");
    }
    Ok(())
}
