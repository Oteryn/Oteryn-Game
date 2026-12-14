use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn panpipe_uses_the_hollow_stone_key_to_earn_one_dungeon_reward() -> TestResult {
    classic_quest_native_fixtures::run("panpipe-journey")
}
