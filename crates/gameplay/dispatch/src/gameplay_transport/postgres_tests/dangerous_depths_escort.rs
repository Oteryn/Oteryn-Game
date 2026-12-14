use super::TestResult;

#[test]
fn dangerous_depths_lost_gnome_step_receipts_replay_and_turn_in() -> TestResult {
    super::qengine_rewards_fixtures::scenario("questpc2-gnomus-ordnance#escort")
}

#[test]
fn dangerous_depths_pack_crawler_bonus_turn_in_is_single_use() -> TestResult {
    super::qengine_rewards_fixtures::scenario("questpc2-gnomus-ordnance#bonus")
}
