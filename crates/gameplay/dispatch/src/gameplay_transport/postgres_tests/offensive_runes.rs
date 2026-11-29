use super::rune_use_bridge_fixtures::{Case, run_case};
use super::{TestResult, fixture};

#[test]
fn offensive_rune_use_dispatch_obeys_open_pvp_and_spends_only_on_hit() -> TestResult {
    super::item_look_fixtures::large_stack(|| {
        fixture::run(async |admin| run_case(admin, Case::StalagmitePlayer).await)
    })
}
