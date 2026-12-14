use super::TestResult;
use super::f_w15d_fixture::{Case, run};

#[test]
fn f_w15d_old_generation_cannot_replay_another_players_pending_lever_use() -> TestResult {
    run(
        "f_w15d_old_generation_cannot_replay_another_players_pending_lever_use",
        Case::CrossActorStaleGeneration,
    )
}
