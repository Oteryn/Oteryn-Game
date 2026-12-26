//! Doors that lead to both sides, through the ordinary USE command.
use super::TestResult;
use super::quest_world_callbacks_fixtures::{callback, literal_uses};
use oteryn_gameplay_quests::quest::side_passages;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

const WALL: &str = "questpc7-grave-scarlett-wall";

// Crystal actions_scarlett.lua:90-96: y 32666 lands at 32668, every other tile at 32666.
#[test]
fn the_metal_wall_of_scarlett_leads_in_and_out() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("scarlett-wall-both-sides", || {
        let wall = callback(WALL)?;
        assert!(side_passages::passage(&wall.key).is_some());
        let appearance = wall.selector.appearance.ok_or("wall appearance")?;
        let beside = Position {
            x: 33395,
            y: 32666,
            floor: -6,
        };
        literal_uses::both_sides(wall, appearance, 1, beside)
    })
}
