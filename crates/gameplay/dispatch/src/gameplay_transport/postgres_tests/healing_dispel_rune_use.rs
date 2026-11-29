use super::TestResult;
use super::fixture::run;
use super::item_look_fixtures::large_stack;
use super::rune_use_bridge_fixtures::{Case, run_case};

#[test]
fn healing_and_dispel_runes_commit_through_item_use() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            run_case(admin.clone(), Case::UltimateHealingSelf).await?;
            run_case(admin, Case::AntidotePlayer).await
        })
    })
}
